//! A provider with a window of its own, that counts for itself and refuses what doesn't fit, and
//! a person who talks to the program for hundreds of turns.

use std::{
    collections::HashSet,
    process::Stdio,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use blinkcode_testkit::{FakeModel, Reply};
use serde_json::{Value, json};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines},
    process::{Child, ChildStdin, ChildStdout},
};

use super::{MODEL, Stage, last_text, said, text_of};

/// The first words of the request for a summary.
pub const WANTS_SUMMARY: &str = "This conversation is getting too long";
/// A picture of the largest size we send, as Claude counts it: squares of 28 pixels.
pub const PICTURE_SIDE: u32 = 1_568;
pub const PICTURE_TOKENS: u64 = 56 * 56;

/// How a provider treats a conversation.
#[derive(Clone)]
pub struct Habits {
    /// What fits, the answer included.
    pub window: u64,
    /// What its list of models says.
    pub listed: u64,
    pub max_output: u64,
    /// Four is usual for English. Fewer means that it counts more tokens than others.
    pub bytes_per_token: f64,
    /// Whether a refusal says how large the window is.
    pub names_window: bool,
    pub usage: Counting,
    /// Cuts the answer where the window ends, instead of refusing.
    pub cuts: bool,
    pub summary: Arc<dyn Fn(u32) -> Reply + Send + Sync>,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Counting {
    Real,
    Nothing,
    /// The same small number each time.
    Nonsense,
}

impl Habits {
    pub fn of(window: u64) -> Self {
        Self {
            window,
            listed: window,
            max_output: (window / 4).min(32_000),
            bytes_per_token: 4.0,
            names_window: true,
            usage: Counting::Real,
            cuts: false,
            summary: Arc::new(|n| Reply::text(&format!("Summary {n}: the work goes on as planned."))),
        }
    }
}

/// What the provider saw.
#[derive(Default)]
pub struct Seen {
    /// Requests that were answered, without those for a summary.
    pub answered: u32,
    pub summaries: u32,
    pub refused: u32,
    /// The size of each answered request.
    pub sizes: Vec<u64>,
    /// How much of it was the same as in the request before.
    pub cached: Vec<u64>,
    /// What was wrong with requests: a call without its result, a rule that is gone.
    pub wrong: Vec<String>,
    /// The last answered request.
    pub last: Value,
    pub last_summary: Value,
    before: Vec<u8>,
}

impl Seen {
    pub fn cache_share(&self) -> f64 {
        self.cached.iter().sum::<u64>() as f64 / self.sizes.iter().sum::<u64>().max(1) as f64
    }
}

type Work = dyn Fn(&Value, u32) -> Reply + Send + Sync;

/// `must_hold` is in every answered request from the first that has it on.
pub async fn provider(
    habits: Habits,
    must_hold: &[&str],
    work: impl Fn(&Value, u32) -> Reply + Send + Sync + 'static,
) -> (Stage, Arc<Mutex<Seen>>) {
    let seen = Arc::new(Mutex::new(Seen::default()));
    let listed = row(MODEL, habits.listed, habits.max_output);
    let must_hold: Vec<String> = must_hold.iter().map(|text| (*text).to_owned()).collect();
    let mut known: HashSet<String> = HashSet::new();
    let known = Arc::new(Mutex::new(std::mem::take(&mut known)));
    let work: Arc<Work> = Arc::new(work);
    let shared = Arc::clone(&seen);
    let model = FakeModel::start_with(move |request| {
        answer(&habits, &request.body, &must_hold, &mut lock(&known), &work, &mut lock(&shared))
    })
    .await
    .unwrap();
    model.route("/api/v1/ai/models", Reply::json(json!({"data": [listed]})));
    let stage = Stage { model, home: tempfile::tempdir().unwrap(), project: tempfile::tempdir().unwrap() };
    (stage, seen)
}

pub fn row(id: &str, window: u64, max_output: u64) -> Value {
    json!({"id": id, "type": "language", "context_window": window, "max_tokens": max_output,
        "modalities": {"input": ["text", "image"]}, "supported_parameters": ["tools"],
        "prices": [{"unit": "input_token", "per": 1_000_000, "usd": 1.0},
                   {"unit": "output_token", "per": 1_000_000, "usd": 5.0}]})
}

pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn answer(
    habits: &Habits,
    body: &Value,
    must_hold: &[String],
    known: &mut HashSet<String>,
    work: &Arc<Work>,
    seen: &mut Seen,
) -> Reply {
    let (bytes, pictures) = measure(body);
    let input = (bytes as f64 / habits.bytes_per_token) as u64 + pictures * PICTURE_TOKENS;
    let wanted = body["max_tokens"].as_u64().or(body["max_completion_tokens"].as_u64()).unwrap_or(0);
    let is_summary = last_text(body).contains(WANTS_SUMMARY);
    if input > habits.window || (!habits.cuts && input + wanted > habits.window) {
        seen.refused += 1;
        let message = if habits.names_window {
            format!(
                "This model's maximum context length is {} tokens. However, you requested {} tokens ({input} in the \
                 messages, {wanted} in the completion).",
                habits.window,
                input + wanted
            )
        } else {
            "Input is too long for requested model.".to_owned()
        };
        return Reply::error(400, json!({"error": {"message": message, "code": "context_length_exceeded"}}));
    }
    check_pairs(body, &mut seen.wrong);
    let reply = if is_summary {
        seen.summaries += 1;
        seen.last_summary = body.clone();
        (habits.summary)(seen.summaries)
    } else {
        let all: String =
            body["messages"].as_array().into_iter().flatten().map(|m| text_of(m) + "\n").collect();
        for text in must_hold {
            if all.contains(text.as_str()) {
                known.insert(text.clone());
            } else if known.contains(text) {
                let at = seen.answered;
                seen.wrong.push(format!("request {at} no longer holds {text:?}"));
            }
        }
        let now = as_sent(body);
        let same = now.iter().zip(&seen.before).take_while(|(a, b)| a == b).count();
        seen.cached.push((same as f64 / habits.bytes_per_token) as u64);
        seen.before = now;
        seen.sizes.push(input);
        seen.answered += 1;
        seen.last = body.clone();
        work(body, seen.answered)
    };
    let left = habits.window.saturating_sub(input);
    let size = |reply: &Reply| (reply.written() as f64 / habits.bytes_per_token) as u64;
    let is_cut = habits.cuts && size(&reply) > left;
    let reply = if is_cut { Reply::text(&prose(1, left)).with_finish("length") } else { reply };
    match habits.usage {
        Counting::Real => {
            let cached = seen.cached.last().copied().unwrap_or(0).min(input);
            let output = size(&reply).min(left);
            reply.with_usage(input, cached, output)
        }
        Counting::Nothing => reply.with_usage(0, 0, 0),
        Counting::Nonsense => reply.with_usage(100, 0, 10),
    }
}

/// As a provider sees it: the tools first, then the messages.
fn as_sent(body: &Value) -> Vec<u8> {
    let mut text = body["tools"].to_string();
    text.push_str(body["messages"].to_string().trim_end_matches(']'));
    text.into_bytes()
}

/// The bytes of everything a model reads, and how many pictures there are.
fn measure(body: &Value) -> (usize, u64) {
    let (mut bytes, mut pictures) = (body["tools"].to_string().len(), 0);
    for message in body["messages"].as_array().into_iter().flatten() {
        bytes += 16;
        match &message["content"] {
            Value::String(text) => bytes += text.len(),
            Value::Array(parts) => {
                for part in parts {
                    match part["text"].as_str() {
                        Some(text) => bytes += text.len(),
                        None => pictures += 1,
                    }
                }
            }
            _ => {}
        }
        for call in message["tool_calls"].as_array().into_iter().flatten() {
            bytes += call["function"]["arguments"].as_str().map_or(0, str::len) + 30;
        }
        bytes += message["reasoning_content"].as_str().map_or(0, str::len);
    }
    (bytes, pictures)
}

/// Every call has one result right behind it, and no result stands alone.
fn check_pairs(body: &Value, wrong: &mut Vec<String>) {
    let mut open: Vec<&str> = Vec::new();
    for (at, message) in body["messages"].as_array().into_iter().flatten().enumerate() {
        if message["role"] == "tool" {
            let id = message["tool_call_id"].as_str().unwrap_or_default();
            match open.iter().position(|other| *other == id) {
                Some(place) => drop(open.remove(place)),
                None => wrong.push(format!("message {at} is a result without its call")),
            }
            continue;
        }
        if !open.is_empty() {
            // Pictures of a result follow as a message of the person.
            wrong.push(format!("message {at} comes before the results of {open:?}"));
            open.clear();
        }
        open.extend(
            message["tool_calls"].as_array().into_iter().flatten().filter_map(|call| call["id"].as_str()),
        );
    }
    if !open.is_empty() {
        wrong.push(format!("the last calls {open:?} have no result"));
    }
}

/// A person at the program, line by line, for as long as they like.
pub struct Person {
    child: Child,
    stdin: ChildStdin,
    lines: Lines<BufReader<ChildStdout>>,
    pub events: Vec<Value>,
    /// What it wrote to standard error so far.
    pub said: Arc<Mutex<String>>,
}

impl Person {
    pub fn at(stage: &Stage, args: &[&str]) -> Self {
        let mut all = vec!["-p", "--input-format", "stream-json", "--output-format", "stream-json"];
        all.extend(args);
        let mut child = stage.command(&all).stdin(Stdio::piped()).spawn().unwrap();
        let lines = BufReader::new(child.stdout.take().unwrap()).lines();
        let said = Arc::new(Mutex::new(String::new()));
        let (mut errors, all) = (BufReader::new(child.stderr.take().unwrap()).lines(), Arc::clone(&said));
        tokio::spawn(async move {
            while let Ok(Some(line)) = errors.next_line().await {
                let mut all = all.lock().unwrap_or_else(PoisonError::into_inner);
                all.push_str(&line);
                all.push('\n');
            }
        });
        Self { stdin: child.stdin.take().unwrap(), child, lines, events: Vec::new(), said }
    }

    pub async fn send(&mut self, line: &str) {
        self.stdin.write_all(format!("{line}\n").as_bytes()).await.unwrap();
    }

    /// Reads up to an event of the main agent that fits.
    pub async fn wait(&mut self, what: &str, fits: impl Fn(&Value) -> bool) -> Value {
        loop {
            // It only ends a test that would go on for ever: a long turn says something all the time.
            let line = match tokio::time::timeout(Duration::from_secs(20), self.lines.next_line()).await {
                Ok(line) => line.unwrap(),
                Err(_) => panic!("20 s of silence before {what}: {:?}", self.errors()),
            };
            let Some(line) = line else {
                panic!("the program ended before {what}: {:?}", self.errors());
            };
            let event: Value = serde_json::from_str(&line).unwrap();
            if !matches!(event["type"].as_str(), Some("text_delta" | "tool_output_delta")) {
                self.events.push(event.clone());
            }
            if event["agent_id"].is_null() && fits(&event) {
                return event;
            }
        }
    }

    /// Says something and gives how the turn ended.
    pub async fn say(&mut self, text: &str) -> String {
        loop {
            self.send(&said(text)).await;
            // Words that come in the moment a turn fails go back to the person, who sends them again.
            let is_over =
                |event: &Value| event["type"] == "turn_finished" || event["type"] == "prompts_returned";
            let event = self.wait("the end of the turn", is_over).await;
            if event["type"] == "turn_finished" {
                return event["outcome"].as_str().unwrap_or_default().to_owned();
            }
        }
    }

    pub async fn turn(&mut self) -> String {
        let ended = self.wait("the end of the turn", |event| event["type"] == "turn_finished").await;
        ended["outcome"].as_str().unwrap_or_default().to_owned()
    }

    pub fn errors(&self) -> Vec<String> {
        let of = |kind: &str, field: &str| -> Vec<String> {
            let kind = self.events.iter().filter(|event| event["type"] == kind);
            kind.filter_map(|event| event[field].as_str()).map(str::to_owned).collect()
        };
        [of("error", "message"), of("compaction_failed", "reason")].concat()
    }

    pub fn count(&self, kind: &str) -> usize {
        self.events.iter().filter(|event| event["type"] == kind).count()
    }

    pub async fn leave(mut self) -> Vec<Value> {
        drop(self.stdin);
        while let Some(line) = self.lines.next_line().await.unwrap() {
            self.events.push(serde_json::from_str(&line).unwrap());
        }
        self.child.wait().await.unwrap();
        self.events
    }

    pub async fn kill(&mut self) {
        self.child.kill().await.unwrap();
    }
}

/// Words that are different each time, of about this many tokens for a server that counts four
/// bytes as one. They are as short as in real prose, so that it counts them about as we do.
pub fn prose(seed: u64, tokens: u64) -> String {
    const WORDS: [&str; 16] = [
        "the", "river", "is", "a", "copper", "gate", "by", "seven", "old", "tables", "and", "we", "sell",
        "it", "in", "winter",
    ];
    let mut text = String::with_capacity(tokens as usize * 4 + 16);
    let mut state = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    let mut count = 0;
    while (text.len() as u64) < tokens * 4 {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        text.push_str(WORDS[(state % 16) as usize]);
        count += 1;
        text.push_str(match count % 14 {
            0 => ".\n",
            7 => ", ",
            _ => " ",
        });
    }
    text
}
