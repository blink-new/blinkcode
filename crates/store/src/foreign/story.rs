//! What every agent's session comes down to, and how it becomes one of ours.

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};

use blinkcode_protocol::{
    Access, EventBody, Message, Part, PermissionMode, Role, Todo, TodoStatus, ToolCall, ToolContent,
    ToolResult, TurnOutcome,
};
use serde_json::{Map, Value, json};

use super::{ForeignSession, ForeignSummary, ImportReport, Stopped, text};
use crate::{
    Result, meta,
    session::{Builder, Header},
};

#[derive(Debug, Default)]
pub(super) struct Story {
    pub model: Option<String>,
    pub cwd: Option<PathBuf>,
    pub steps: Vec<(u64, Step)>,
    /// Files that changed by a way the messages don't show, such as a patch inside a command.
    /// With the number of steps before it.
    pub changed: Vec<(usize, PathBuf)>,
    /// Pieces nobody here knows.
    pub unknown: usize,
    /// How it ended, when the file says so. Whoever adds a later step clears it.
    pub stopped: Option<Stopped>,
}

#[derive(Debug)]
pub(super) enum Step {
    /// A message of the person, the model or a tool.
    Message(Message),
    /// Everything before it was replaced by this text for the model.
    Summary(String),
    /// Only for the person to see.
    Note(String),
}

impl Story {
    pub fn add(&mut self, at: u64, step: Step) {
        if matches!(step, Step::Message(_)) {
            self.stopped = None;
        }
        self.steps.push((at, step));
    }

    /// Add parts to a message. Parts of one answer that come one by one become one message.
    pub fn say(&mut self, at: u64, role: Role, parts: Vec<Part>, goes_on: bool) {
        if parts.is_empty() {
            return;
        }
        if goes_on
            && let Some((_, Step::Message(last))) =
                self.steps.iter_mut().rev().find(|(_, step)| matches!(step, Step::Message(_)))
            && last.role == role
        {
            last.parts.extend(parts);
            return;
        }
        self.add(at, Step::Message(Message { role, parts }));
    }

    /// A piece this version doesn't know is kept as text.
    pub fn unknown(&mut self, at: u64, what: &str, value: &Value) {
        self.unknown += 1;
        self.add_note(at, format!("[{what}] {value}"));
    }

    pub fn add_note(&mut self, at: u64, note: String) {
        self.steps.push((at, Step::Note(note)));
    }

    /// Take back the last prompts and everything after them.
    pub fn drop_turns(&mut self, count: usize) {
        for _ in 0..count {
            let Some(last) = self.steps.iter().rposition(|(_, step)| is_prompt(step)) else { return };
            self.steps.truncate(last);
        }
        // The files stay changed. What comes from now on comes after that.
        let steps = self.steps.len();
        self.changed.iter_mut().for_each(|(at, _)| *at = steps.min(*at));
    }

    /// Run every text through `hide`, also those inside the arguments of calls.
    pub fn hide(&mut self, hide: &dyn Fn(&str) -> String) {
        for (_, step) in &mut self.steps {
            let message = match step {
                Step::Summary(text) | Step::Note(text) => {
                    *text = hide(text);
                    continue;
                }
                Step::Message(message) => message,
            };
            for part in &mut message.parts {
                match part {
                    Part::Text { text } | Part::Reasoning { text, .. } => *text = hide(text),
                    Part::ToolCall(call) => call.arguments = hide_in_json(&call.arguments, hide),
                    Part::ToolResult(result) => {
                        for content in &mut result.content {
                            if let ToolContent::Text { text } = content {
                                *text = hide(text);
                            }
                        }
                    }
                    // Late tools are ours, and no other agent's file has any.
                    Part::Image { .. } | Part::LateTools { .. } => {}
                }
            }
        }
        if let Some(Stopped::Error(said)) = &mut self.stopped {
            *said = hide(said);
        }
    }

    pub fn is_empty(&self) -> bool {
        !self.steps.iter().any(|(_, step)| matches!(step, Step::Message(_)))
    }

    fn messages(&self) -> impl Iterator<Item = &Message> {
        self.steps
            .iter()
            .filter_map(|(_, step)| if let Step::Message(message) = step { Some(message) } else { None })
    }

    pub fn report(&self) -> ImportReport {
        ImportReport {
            messages: self.messages().count(),
            tool_calls: self.messages().map(|message| message.tool_calls().count()).sum(),
            edited: self.edited(),
            unknown: self.unknown,
            known_already: false,
        }
    }

    /// Files changed by calls that did not fail, each once, in order.
    fn edited(&self) -> Vec<PathBuf> {
        let mut seen = HashSet::new();
        self.answered()
            .filter(|(_, _, result)| !result.is_error)
            .flat_map(|(_, call, _)| changed_files(call))
            .chain(self.changed.iter().map(|(_, path)| path.clone()))
            // One tool names it from the folder, another one from the root.
            .filter(|path| seen.insert(self.whole(path)))
            .collect()
    }

    fn whole(&self, path: &Path) -> PathBuf {
        self.cwd.as_ref().map_or_else(|| path.to_owned(), |cwd| cwd.join(path))
    }

    /// Every call that has a result, in the order of the results. Some models count the ids of their calls from
    /// the start in every answer, so a result belongs to the last call before it that has its id. With the
    /// step it came in.
    fn answered(&self) -> impl Iterator<Item = (usize, &ToolCall, &ToolResult)> {
        let mut open: HashMap<&str, &ToolCall> = HashMap::new();
        let messages = self.steps.iter().enumerate().filter_map(|(at, (_, step))| match step {
            Step::Message(message) => Some((at, message)),
            _ => None,
        });
        let parts = messages.flat_map(|(at, message)| message.parts.iter().map(move |part| (at, part)));
        parts.filter_map(move |(at, part)| match part {
            Part::ToolCall(call) => {
                open.insert(&call.id, call);
                None
            }
            Part::ToolResult(result) => Some((at, open.remove(result.call_id.as_str())?, result)),
            _ => None,
        })
    }

    fn todos(&self) -> Vec<Todo> {
        let mut todos = Vec::new();
        for call in self.messages().flat_map(Message::tool_calls) {
            let Ok(input) = serde_json::from_str::<Value>(&call.arguments) else { continue };
            let status = |value: &Value| match text(value, "status") {
                Some("completed" | "done") => TodoStatus::Done,
                Some("in_progress") => TodoStatus::InProgress,
                _ => TodoStatus::Pending,
            };
            let named = |value: &Value| {
                ["text", "content", "step", "subject"]
                    .iter()
                    .find_map(|name| text(value, name))
                    .map(str::to_owned)
            };
            match call.name.as_str() {
                "TodoWrite" => {
                    let list = input.get("todos").and_then(Value::as_array).into_iter().flatten();
                    todos = list
                        .filter_map(|one| Some(Todo { text: named(one)?, status: status(one) }))
                        .collect();
                }
                // A list that grows by one call for each step.
                "TaskCreate" => {
                    todos.extend(named(&input).map(|text| Todo { text, status: TodoStatus::Pending }))
                }
                "TaskUpdate" => {
                    let number =
                        input.get("taskId").and_then(|id| id.as_u64().or_else(|| id.as_str()?.parse().ok()));
                    let place = number.and_then(|n| usize::try_from(n).ok()?.checked_sub(1));
                    if let (Some(todo), true) =
                        (place.and_then(|i| todos.get_mut(i)), input.get("status").is_some())
                    {
                        todo.status = status(&input);
                    }
                }
                _ => {}
            }
        }
        todos
    }

    /// The last failure that nothing made good later: for an edit a change of the same file, for
    /// anything else the same tool.
    fn last_failure(&self) -> Option<String> {
        struct Failure<'a> {
            at: usize,
            tool: &'a str,
            files: Vec<PathBuf>,
            what: String,
        }
        let mut open: Vec<Failure<'_>> = Vec::new();
        for (at, call, result) in self.answered() {
            let texts = result.content.iter().filter_map(|content| match content {
                ToolContent::Text { text } => Some(text.as_str()),
                ToolContent::Image { .. } => None,
            });
            let said = texts.collect::<Vec<_>>().join("\n");
            let missed = missed_lines(&said).filter(|_| result.is_error);
            let files = match missed {
                Some((path, _)) => vec![self.whole(Path::new(path))],
                None => changed_files(call).iter().map(|path| self.whole(path)).collect(),
            };
            open.retain(|old| {
                if old.files.is_empty() {
                    old.tool != call.name
                } else {
                    !files.iter().any(|path| old.files.contains(path))
                }
            });
            if !result.is_error {
                continue;
            }
            let what = if let Some((path, lines)) = missed {
                let path = Path::new(path);
                let path = self.cwd.as_ref().and_then(|cwd| path.strip_prefix(cwd).ok()).unwrap_or(path);
                meta::one_line(&format!("{}: these lines are not there: {lines}", path.display()))
            } else {
                let said = Some(why_it_failed(&said)).filter(|said| !said.is_empty());
                title_of(call) + &said.map(|said| format!(": {said}")).unwrap_or_default()
            };
            open.push(Failure { at, tool: &call.name, files, what });
        }
        // What a script changed is only told beside the messages.
        let was_mended = |old: &Failure<'_>| {
            self.changed.iter().any(|(at, path)| *at > old.at + 1 && old.files.contains(&self.whole(path)))
        };
        open.into_iter().rfind(|old| !was_mended(old)).map(|old| old.what)
    }

    pub fn summary(&self, of: &ForeignSession, still_open: Option<bool>) -> ForeignSummary {
        let prompts: Vec<String> = self
            .steps
            .iter()
            .filter(|(_, step)| is_prompt(step))
            .filter_map(
                |(_, step)| if let Step::Message(message) = step { Some(message.plain_text()) } else { None },
            )
            .filter(|text| !text.trim().is_empty())
            .collect();
        let says_something =
            |text: &&String| text.split_whitespace().count() >= 4 || text.chars().count() >= 20;
        let task = prompts.iter().rev().find(says_something).or(prompts.first()).cloned().unwrap_or_default();
        let ends_with_answer = self.messages().last().is_some_and(|message| {
            message.role == Role::Assistant
                && message.tool_calls().next().is_none()
                && !message.plain_text().is_empty()
        });
        let stopped = match &self.stopped {
            Some(stopped) => stopped.clone(),
            None if ends_with_answer => Stopped::Finished,
            None => Stopped::Unknown,
        };
        ForeignSummary {
            task,
            prompts,
            answers: self.messages().filter(|message| message.role == Role::Assistant).count(),
            steps: self.todos(),
            edited: self.edited(),
            last_failure: self.last_failure(),
            stopped,
            stopped_at: self.steps.last().map_or(of.used_at, |(at, _)| *at),
            still_open,
            model: self.model.clone(),
            tokens: self.tokens(),
        }
    }

    /// An estimate: four characters a token, fewer in scripts that say more with each.
    fn tokens(&self) -> u64 {
        let of_text = |text: &str| {
            let (short, long) = text
                .chars()
                .fold((0u64, 0u64), |(a, b), c| if c.is_ascii() { (a + 1, b) } else { (a, b + 1) });
            short / 4 + long * 2 / 3
        };
        const PICTURE: u64 = 1500;
        let start = self.steps.iter().rposition(|(_, step)| matches!(step, Step::Summary(_))).unwrap_or(0);
        self.steps[start..]
            .iter()
            .map(|(_, step)| match step {
                Step::Summary(text) => of_text(text),
                Step::Message(message) => message
                    .parts
                    .iter()
                    .map(|part| match part {
                        Part::Text { text } => of_text(text),
                        Part::Reasoning { .. } | Part::LateTools { .. } => 0,
                        Part::Image { .. } => PICTURE,
                        Part::ToolCall(call) => of_text(&call.arguments) + 10,
                        Part::ToolResult(result) => result
                            .content
                            .iter()
                            .map(|c| match c {
                                ToolContent::Text { text } => of_text(text),
                                ToolContent::Image { .. } => PICTURE,
                            })
                            .sum(),
                    })
                    .sum(),
                Step::Note(_) => 0,
            })
            .sum()
    }

    /// Write it as a session of ours: the same events as if it had happened here.
    pub fn write(self, builder: &mut Builder, header: &Header, from: &ForeignSession) -> Result<()> {
        let stopped = self.summary(from, None).stopped;
        let model = self.model.clone().unwrap_or_else(|| "unknown".into());
        let begin = self.steps.first().map_or(from.used_at, |(at, _)| *at);
        let started = EventBody::SessionStarted {
            session_id: header.id.to_string(),
            cwd: header.cwd.clone(),
            model,
            permission_mode: PermissionMode::Default,
            effort: None,
            // Its model has a name that only means something there.
            provider: Some(from.agent.to_string()),
            version: env!("CARGO_PKG_VERSION").into(),
            forked_from: None,
        };
        builder.add(begin, None, started)?;
        let (mut turn, mut turn_began) = (0, begin);
        let mut at = begin;
        let end_turn =
            |builder: &mut Builder, at: u64, (turn, began): (u64, u64), outcome: TurnOutcome| -> Result<()> {
                if turn > 0 {
                    let duration_ms = at.saturating_sub(began);
                    builder.add(at, None, EventBody::TurnFinished { turn, outcome, duration_ms })?;
                }
                Ok(())
            };
        for (when, step) in self.steps {
            if is_prompt(&step) {
                end_turn(builder, at, (turn, turn_began), TurnOutcome::Done)?;
                (turn, turn_began) = (turn + 1, when);
                builder.add(when, None, EventBody::TurnStarted { turn })?;
            }
            at = at.max(when);
            match step {
                Step::Message(message) => {
                    let calls: Vec<ToolCall> = message.tool_calls().cloned().collect();
                    for part in &message.parts {
                        if let Part::ToolResult(result) = part {
                            let (call_id, result) = (result.call_id.clone(), result.clone());
                            builder.add(
                                at,
                                None,
                                EventBody::ToolFinished { call_id, result, duration_ms: 0, display: None },
                            )?;
                        }
                    }
                    builder.add(at, None, EventBody::MessageAdded { message })?;
                    for call in calls {
                        let (access, title) = (access_of(&call), title_of(&call));
                        builder.add(at, None, EventBody::ToolStarted { call, access, title })?;
                    }
                }
                Step::Summary(text) => {
                    let compacted = EventBody::Compacted {
                        before_tokens: 0,
                        after_tokens: 0,
                        summary: text.clone(),
                        start: Some(text),
                        kept_from: None,
                        cleared_before: None,
                    };
                    builder.add(at, None, compacted)?;
                }
                Step::Note(text) => {
                    builder.add(at, None, EventBody::Notice { text })?;
                }
            }
        }
        let outcome = match stopped {
            Stopped::Finished => TurnOutcome::Done,
            Stopped::Interrupted | Stopped::Unknown => TurnOutcome::Interrupted,
            Stopped::UsageLimit | Stopped::Error(_) => TurnOutcome::Failed,
        };
        end_turn(builder, at, (turn, turn_began), outcome)?;
        let text = format!("Brought in from {}. The original is unchanged.", from.agent);
        builder.add(at, None, EventBody::Notice { text })?;
        Ok(())
    }
}

/// The file and the lines that a patch didn't find in it, as Codex and OpenCode say it.
fn missed_lines(output: &str) -> Option<(&str, &str)> {
    let (_, rest) = output.split_once("Failed to find expected lines in ")?;
    let (path, lines) = rest.split_once(":\n")?;
    (!path.contains('\n')).then_some((path, lines))
}

/// Programs say at the end what went wrong, below the steps that led to it.
fn why_it_failed(output: &str) -> String {
    let numbers = ["exit code", "process exited with code", "script failed", "wall time", "output:"];
    let says_more = |line: &&str| {
        let line = line.trim().to_lowercase();
        !line.is_empty() && !numbers.iter().any(|start| line.starts_with(start))
    };
    let said: Vec<&str> = output.lines().filter(says_more).collect();
    let all = meta::one_line(&said.join(" "));
    if all.chars().count() <= 100 { all } else { meta::one_line(said.last().unwrap_or(&output)) }
}

/// Between quotes that JSON has escaped, a key is not found. So each text by itself.
fn hide_in_json(written: &str, hide: &dyn Fn(&str) -> String) -> String {
    fn each(value: &mut Value, name: &str, hide: &dyn Fn(&str) -> String) {
        match value {
            Value::String(text) => {
                // `{"password": "…"}`: the name says what the value alone doesn't.
                let with_name = format!("{name}: \"{text}\"");
                let hidden = hide(&with_name);
                *text = match hidden.strip_prefix(&format!("{name}: \"")).and_then(|h| h.strip_suffix('"')) {
                    Some(inside) if hidden != with_name => inside.to_owned(),
                    _ => hide(text),
                };
            }
            Value::Array(values) => values.iter_mut().for_each(|value| each(value, name, hide)),
            Value::Object(fields) => fields.iter_mut().for_each(|(name, value)| each(value, name, hide)),
            _ => {}
        }
    }
    match serde_json::from_str::<Value>(written) {
        Ok(mut value) => {
            each(&mut value, "", hide);
            value.to_string()
        }
        Err(_) => hide(written),
    }
}

fn is_prompt(step: &Step) -> bool {
    matches!(step, Step::Message(message) if message.role == Role::User)
}

/// The name and arguments our own tool would have, so that the model finds what it knows and
/// the screen shows it like any other. What has no counterpart stays as it is.
pub(super) fn our_call(id: &str, name: &str, input: Value) -> ToolCall {
    let mut fields = match input {
        Value::Object(fields) => fields,
        Value::Null => Map::new(),
        other => Map::from_iter([("input".to_owned(), other)]),
    };
    let is_patch = fields.get("patchText").is_some_and(Value::is_string);
    let mut rename = |from: &str, to: &str| {
        // In its place: the order is part of what the model wrote.
        if fields.contains_key(from) {
            let all = std::mem::take(&mut fields).into_iter();
            fields =
                all.map(|(name, value)| (if name == from { to.to_owned() } else { name }, value)).collect();
        }
    };
    let name = match name {
        "bash" | "shell" | "shell_command" | "exec_command" | "local_shell" => {
            rename("cmd", "command");
            // `["bash", "-lc", "make"]` is `make`.
            if let Some(Value::Array(words)) = fields.get("command") {
                let words: Vec<&str> = words.iter().filter_map(Value::as_str).collect();
                let command = match words.as_slice() {
                    [shell, flag, script] if shell.ends_with("sh") && flag.starts_with('-') => {
                        (*script).to_owned()
                    }
                    words => words.join(" "),
                };
                fields.insert("command".into(), command.into());
            }
            "Bash"
        }
        "read" | "edit" | "write" | "multiedit" => {
            for (from, to) in [
                ("filePath", "file_path"),
                ("path", "file_path"),
                ("oldString", "old_string"),
                ("newString", "new_string"),
                ("replaceAll", "replace_all"),
            ] {
                rename(from, to);
            }
            match name {
                "read" => "Read",
                "write" => "Write",
                _ => "Edit",
            }
        }
        // With a GPT model OpenCode edits by the same patches as Codex.
        "patch" if is_patch => "apply_patch",
        "glob" => "Glob",
        "grep" => "Grep",
        "webfetch" => "WebFetch",
        "websearch" => "WebSearch",
        "task" => "Task",
        "skill" => "Skill",
        "todowrite" => "TodoWrite",
        "update_plan" => {
            rename("plan", "todos");
            "TodoWrite"
        }
        other => other,
    };
    ToolCall { id: id.into(), name: name.into(), arguments: Value::Object(fields).to_string() }
}

/// The files a call of an editing tool changes.
fn changed_files(call: &ToolCall) -> Vec<PathBuf> {
    let Ok(input) = serde_json::from_str::<Value>(&call.arguments) else { return Vec::new() };
    match call.name.as_str() {
        "Edit" | "Write" | "MultiEdit" | "NotebookEdit" => ["file_path", "notebook_path"]
            .iter()
            .find_map(|name| text(&input, name))
            .map(PathBuf::from)
            .into_iter()
            .collect(),
        "apply_patch" => {
            let patch = ["input", "patch", "patchText"]
                .iter()
                .find_map(|name| text(&input, name))
                .unwrap_or_default();
            let names = ["*** Add File: ", "*** Update File: ", "*** Delete File: ", "*** Move to: "];
            patch
                .lines()
                .filter_map(|line| names.iter().find_map(|name| line.strip_prefix(name)))
                .map(|p| p.trim().into())
                .collect()
        }
        _ => Vec::new(),
    }
}

fn access_of(call: &ToolCall) -> Access {
    let input: Value = serde_json::from_str(&call.arguments).unwrap_or(json!({}));
    let changed = changed_files(call);
    if !changed.is_empty() {
        return Access::Write { paths: changed };
    }
    match (call.name.as_str(), text(&input, "command"), text(&input, "file_path"), text(&input, "url")) {
        ("Bash", Some(command), ..) => Access::Execute {
            command: command.into(),
            cwd: PathBuf::new(),
            unconfined_reason: None,
            hosts: Vec::new(),
        },
        ("Read", _, Some(path), _) => Access::Read { paths: vec![path.into()] },
        ("WebFetch", _, _, Some(url)) => Access::Network { url: url.into() },
        _ => Access::None,
    }
}

fn title_of(call: &ToolCall) -> String {
    let input: Value = serde_json::from_str(&call.arguments).unwrap_or(json!({}));
    let changed = changed_files(call);
    if let Some(path) = changed.first() {
        let more = if changed.len() > 1 { format!(" and {} more", changed.len() - 1) } else { String::new() };
        return meta::one_line(&format!("{}{more}", path.display()));
    }
    let says = ["command", "file_path", "pattern", "url", "query", "description", "skill"];
    meta::one_line(says.iter().find_map(|name| text(&input, name)).unwrap_or(&call.name))
}

/// A picture as every agent writes it into JSON: `data:image/png;base64,…`.
pub(super) fn picture(url: &str) -> Option<Part> {
    let (media_type, data) = url.strip_prefix("data:")?.split_once(";base64,")?;
    media_type.starts_with("image/").then(|| Part::Image { media_type: media_type.into(), data: data.into() })
}

/// Whether an error means that a limit was reached.
pub(super) fn is_limit(kind: &str, message: &str) -> bool {
    let (kind, message) = (kind.to_lowercase(), message.to_lowercase());
    [
        "rate_limit",
        "ratelimit",
        "usage_limit",
        "spend_limit",
        "budget_exceeded",
        "credits_depleted",
        "quota",
        "billing",
    ]
    .iter()
    .any(|word| kind.contains(word))
        || ["usage limit", "rate limit", "limit reached", "quota", "out of credits", "too many requests"]
            .iter()
            .any(|words| message.contains(words))
}

pub(super) fn stopped_by(kind: &str, message: &str) -> Stopped {
    if is_limit(kind, message) {
        return Stopped::UsageLimit;
    }
    let said = meta::one_line(if message.is_empty() { kind } else { message });
    Stopped::Error(said)
}
