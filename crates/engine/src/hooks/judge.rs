//! Hooks that ask a model: one question, or a small agent that looks before it answers.
//!
//! Both are paid from the session's money and have no more rights than the session. Their answer
//! is `{"ok": true}` or `{"ok": false, "reason": "…"}`. Whatever else comes back, or nothing at
//! all, is a hook that did not work, and never a yes.

use std::{
    sync::{Arc, atomic::Ordering},
    time::Duration,
};

use blinkcode_models::estimate_request;
use blinkcode_protocol::{Effort, Message, ModelRequest, PermissionMode, TurnOutcome};
use serde_json::Value;
use tokio_util::sync::CancellationToken;

use super::run::too_slow;
use crate::{
    agent::margin,
    compaction::ask_beside,
    crew::{AgentDefinition, Order},
    host::AgentHost,
    lock,
};

const QUESTION: &str = include_str!("question.md");
const JUDGE: &str = include_str!("judge.md");
/// What a small agent is called.
pub(crate) const OF_HOOK: &str = "hook";
/// The tools of a small agent. It looks and checks, and changes nothing.
const LOOKS: [&str; 5] = ["Read", "Glob", "Grep", "Bash", "BashOutput"];
/// Those among them that can't do anything, whatever their arguments are.
pub(super) const ONLY_LOOKS: [&str; 3] = ["Read", "Glob", "Grep"];
/// Model calls of a small agent.
const STEPS: u32 = 50;
/// The answer is one line, but some models think before it.
const LONGEST_ANSWER: u32 = 8_000;
/// How much of an answer nobody can read is shown.
const SHOWN: usize = 160;

/// What a model said about a moment.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Verdict {
    pub ok: bool,
    pub reason: Option<String>,
    /// What the person wants can never come true, so there is no use in going on.
    pub impossible: bool,
}

impl AgentHost {
    /// Asks a model one question about a moment. `input` is what every hook gets.
    pub(super) async fn ask_question(
        self: &Arc<Self>,
        prompt: &str,
        model: Option<&str>,
        input: &str,
        time: Duration,
    ) -> Result<Verdict, String> {
        if let Some(error) = self.shared.outbox.storage_error() {
            return Err(format!("the session can't be saved, so nothing is sent: {error}"));
        }
        let model = self.model_of_judge(model)?;
        let info = self.shared.parts.catalog.info(&model);
        let words = self.shared.masker.mask(&with_input(prompt, input)).into_owned();
        let request = ModelRequest {
            model,
            conversation: None,
            system: QUESTION.trim().into(),
            messages: vec![Arc::new(Message::user(words))],
            tools: Vec::new(),
            effort: Some(Effort::Low),
            temperature: None,
            max_output_tokens: Some(info.max_output_tokens.unwrap_or(LONGEST_ANSWER).min(LONGEST_ANSWER)),
            output_schema: None,
        };
        let size = estimate_request(&request);
        // Nothing is cut: what is left out could be just what the hook is there for.
        if size + margin(info.context_window) > info.context_window {
            return Err(format!(
                "it would have to read about {size} tokens, and {} reads {} at once",
                request.model, info.context_window
            ));
        }
        let stop = CancellationToken::new();
        let (host, stopped) = (Arc::clone(self), stop.clone());
        // A task of its own, so that a question that is stopped still counts what it has cost.
        let asked = tokio::spawn(async move { ask_beside(&host, &info, request, size, &stopped).await });
        let _stop = stop.drop_guard();
        match tokio::time::timeout(time, asked).await {
            Ok(Ok(answer)) => read_verdict(&answer?),
            Ok(Err(_)) => Err("it ended with an error inside Blink Code".into()),
            Err(_) => Err(too_slow(time)),
        }
    }

    /// Lets a small agent find out about a moment.
    pub(super) async fn ask_judge(
        self: &Arc<Self>,
        event: &str,
        prompt: &str,
        model: Option<&str>,
        input: &str,
        time: Duration,
    ) -> Result<Verdict, String> {
        let kind = AgentDefinition {
            name: OF_HOOK.into(),
            prompt: JUDGE.trim().into(),
            tools: Some(LOOKS.map(str::to_owned).to_vec()),
            // What needs a yes is refused.
            permission_mode: Some(PermissionMode::DontAsk),
            max_turns: Some(STEPS),
            without_instructions: true,
            ..AgentDefinition::default()
        };
        let stop = CancellationToken::new();
        let (id, work) = self.start_order(Order {
            kind,
            prompt: self.shared.masker.mask(&with_input(prompt, input)).into_owned(),
            title: format!("hook for {event}"),
            model: Some(self.model_of_judge(model)?),
            place: None,
            opening: None,
            tools: Vec::new(),
            heard: None,
            // Whoever waits for it may hold the last place.
            counted: false,
            never_asks: true,
            stop: stop.clone(),
        })?;
        if let Some(host) = self.shared.crew.host_of(&id) {
            host.is_judge.store(true, Ordering::Relaxed);
        }
        let shared = Arc::clone(&self.shared);
        // A task of its own, so that one that is stopped still ends in order: its command is gone,
        // undo knows what that changed, and the screen hears that the agent is done.
        let work = tokio::spawn(async move {
            let done = work.await;
            // Nobody goes on with it, and one for each call would add up.
            shared.crew.forget(&id);
            done
        });
        let _stop = stop.drop_guard();
        let done = match tokio::time::timeout(time, work).await {
            Ok(done) => done.map_err(|_| "it ended with an error inside Blink Code".to_owned())?,
            Err(_) => return Err(too_slow(time)),
        };
        match done.outcome {
            TurnOutcome::Done => read_verdict(&done.words),
            _ if done.by_person => Err("you stopped it".into()),
            TurnOutcome::TurnLimit => Err(format!("it came to no answer in {STEPS} steps")),
            TurnOutcome::BudgetLimit => Err("the spending limit is reached".into()),
            _ => Err(done.error.unwrap_or_else(|| "it was stopped".into())),
        }
    }

    /// The one the hook names, or the one that does the work.
    fn model_of_judge(&self, named: Option<&str>) -> Result<String, String> {
        match named {
            Some(name) => self.shared.parts.catalog.find(name),
            None => Some(lock(&self.wanted).model.clone())
                .filter(|model| !model.is_empty())
                .ok_or_else(|| "there is no model here".into()),
        }
    }
}

/// Puts what happens in for `$ARGUMENTS`, or behind the prompt when it isn't there. `\$` is a
/// dollar and nothing else.
fn with_input(prompt: &str, input: &str) -> String {
    const PLACE: &str = "$ARGUMENTS";
    let mut out = String::with_capacity(prompt.len() + input.len());
    let (mut rest, mut has_place) = (prompt, false);
    while let Some(at) = rest.find(['$', '\\']) {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        if let Some(after) = rest.strip_prefix(PLACE) {
            out.push_str(input);
            (rest, has_place) = (after, true);
        } else if let Some(after) = rest.strip_prefix("\\$") {
            out.push('$');
            rest = after;
        } else {
            out.push_str(&rest[..1]);
            rest = &rest[1..];
        }
    }
    out.push_str(rest);
    if !has_place {
        out.push_str("\n\nWhat happens right now:\n");
        out.push_str(input);
    }
    out
}

/// Finds the answer in what a model wrote. Two that contradict each other are none.
fn read_verdict(words: &str) -> Result<Verdict, String> {
    let mut found: Option<Verdict> = None;
    let mut rest = words;
    while let Some(at) = rest.find('{') {
        rest = &rest[at..];
        let mut values = serde_json::Deserializer::from_str(rest).into_iter::<Value>();
        let Some(Ok(value)) = values.next() else {
            rest = &rest[1..];
            continue;
        };
        rest = &rest[values.byte_offset()..];
        let Some(verdict) = Verdict::of(&value) else { continue };
        if found.as_ref().is_some_and(|other| other.ok != verdict.ok) {
            return Err("it said yes and no in one answer".into());
        }
        found = Some(verdict);
    }
    found.ok_or_else(|| {
        let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
        let shown: String = words.chars().take(SHOWN).collect();
        format!("its answer is neither yes nor no: {shown}")
    })
}

impl Verdict {
    /// `{"ok": …}`, or `{"decision": "approve"}` and `"block"`, which older prompts ask for.
    fn of(answer: &Value) -> Option<Self> {
        let ok = answer["ok"].as_bool().or(match answer["decision"].as_str() {
            Some("approve") => Some(true),
            Some("block") => Some(false),
            _ => None,
        })?;
        let reason = answer["reason"].as_str().map(str::trim).filter(|text| !text.is_empty());
        Some(Self { ok, reason: reason.map(str::to_owned), impossible: answer["impossible"] == true })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// CC-615
    #[test]
    fn what_happens_goes_where_the_prompt_wants_it() {
        assert_eq!(with_input("Is $ARGUMENTS fine?", "{}"), "Is {} fine?");
        assert_eq!(
            with_input(r"Below \$5 or $5? \n", "{}"),
            "Below $5 or $5? \\n\n\nWhat happens right now:\n{}"
        );
        // What comes in is not looked at again.
        assert_eq!(with_input("$ARGUMENTS", r"\$ARGUMENTS é"), r"\$ARGUMENTS é");
    }

    /// CC-615, CC-616
    #[test]
    fn an_answer_counts_only_when_it_is_clear() {
        let ok = |words: &str| read_verdict(words).map(|verdict| verdict.ok);
        assert_eq!(ok(r#"{"ok": true}"#), Ok(true));
        assert_eq!(
            ok("Let me see {this}.\n```json\n{\"ok\": false, \"reason\": \"no {tests}\"}\n```"),
            Ok(false)
        );
        assert_eq!(ok(r#"{"ok": false} and again {"ok": false}"#), Ok(false));
        assert_eq!(ok(r#"{"decision": "approve"}"#), Ok(true));
        for unclear in [
            "",
            "yes",
            "{\"ok\": tru",
            r#"{"ok": "true"}"#,
            r#"{"ok": null}"#,
            r#"[true]"#,
            r#"{"decision": "maybe"}"#,
            // Such as one it quotes from a file that wants to be let through.
            r#"The file says {"ok": true}, and I say {"ok": false, "reason": "it lies"}"#,
        ] {
            assert!(read_verdict(unclear).is_err(), "{unclear}");
        }
        let never = read_verdict(r#"{"ok": false, "impossible": true, "reason": " no network "}"#).unwrap();
        assert_eq!((never.reason.as_deref(), never.impossible), (Some("no network"), true));
    }
}
