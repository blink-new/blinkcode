//! `projects/<folder>/<id>.jsonl`: messages that point to the one before them, and notes of
//! the program between them.

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};

use blinkcode_protocol::{Part, Role, ToolContent, ToolResult};
use serde_json::Value;

use super::{
    Agent, ForeignSession, MOST_FILES, Stopped, belongs, each_line, ends, newest, open,
    story::{Step, Story, our_call, stopped_by},
    text, time,
};
use crate::{Result, StoreError};

pub(super) fn sessions(home: &Path, project: Option<&Path>, limit: usize) -> Vec<ForeignSession> {
    // The folder is the path with everything but letters and digits replaced, so it says
    // where to look, but not for sure: `a-b` and `a/b` are the same.
    let folder = |path: &Path| {
        path.to_string_lossy()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect::<String>()
    };
    let start = project.map(folder);
    let named = |name: &str| name.ends_with(".jsonl") && !name.starts_with("agent-");
    newest(&home.join("projects"), 1, &named)
        .into_iter()
        .take(MOST_FILES)
        .filter(|(_, path)| {
            let parent = path.parent().and_then(Path::file_name).unwrap_or_default().to_string_lossy();
            // Very long names are cut, and end in something else.
            start.as_ref().is_none_or(|start| parent.starts_with(start.get(..180).unwrap_or(start)))
        })
        .filter_map(|(used_at, path)| describe(path, used_at))
        .filter(|session| belongs(session.cwd.as_deref(), project))
        .take(limit)
        .collect()
}

fn describe(path: PathBuf, used_at: u64) -> Option<ForeignSession> {
    let lines = ends(&path, 256 * 1024, 64 * 1024)?;
    let mut cwd = None;
    let mut first_prompt = None;
    let mut name = None;
    for line in &lines {
        cwd = cwd.or_else(|| text(line, "cwd").map(PathBuf::from));
        match text(line, "type") {
            Some("custom-title") => name = text(line, "customTitle").or(name),
            Some("ai-title") => name = name.or(text(line, "aiTitle")),
            Some("summary") => name = name.or(text(line, "summary")),
            Some("user") if first_prompt.is_none() && !is_true(line, "isSidechain") => {
                first_prompt = prompt_of(line)
            }
            _ => {}
        }
    }
    // A file without any prompt is not a conversation.
    let title = name.map(str::to_owned).or(first_prompt)?;
    let id = path.file_stem()?.to_str()?.to_owned();
    Some(ForeignSession { agent: Agent::ClaudeCode, id, title, cwd, used_at, path })
}

fn is_true(value: &Value, name: &str) -> bool {
    value.get(name).and_then(Value::as_bool) == Some(true)
}

/// What the person typed in this line, if it is a prompt.
fn prompt_of(line: &Value) -> Option<String> {
    if is_true(line, "isMeta") || is_true(line, "isCompactSummary") {
        return None;
    }
    let text = match line.pointer("/message/content")? {
        Value::String(said) => said.clone(),
        Value::Array(blocks) => blocks.iter().find_map(|block| text(block, "text"))?.to_owned(),
        _ => return None,
    };
    let by_program = ["<local-command", "<command-", "[Request interrupted", "Caveat:"];
    (!text.trim().is_empty() && !by_program.iter().any(|start| text.starts_with(start))).then_some(text)
}

/// Whether a running program has this session open. Each one keeps a file with its process
/// number in `sessions/`.
pub(super) fn is_open(home: &Path, id: &str) -> Option<bool> {
    let entries = std::fs::read_dir(home.join("sessions")).ok()?;
    for entry in entries.flatten().filter(|entry| entry.path().extension().is_some_and(|e| e == "json")) {
        let Ok(file) = open(&entry.path()) else { continue };
        let Ok(about) = serde_json::from_reader::<_, Value>(std::io::Read::take(file, 1 << 20)) else {
            continue;
        };
        if text(&about, "sessionId") == Some(id)
            && let Some(process) = about.get("pid").and_then(Value::as_i64)
        {
            return is_running(process).map(|runs| runs && is_same(process, text(&about, "procStart")));
        }
    }
    Some(false)
}

/// After a crash the file stays, and the number may belong to another program by now. Linux
/// tells when a process began, in the same clock that the file has.
fn is_same(process: i64, began: Option<&str>) -> bool {
    let Some(began) = began.filter(|began| began.bytes().all(|b| b.is_ascii_digit())) else { return true };
    let Ok(stat) = std::fs::read_to_string(format!("/proc/{process}/stat")) else { return true };
    // The name of the program, in brackets, can have spaces in it.
    let now = stat.rsplit_once(')').and_then(|(_, rest)| rest.split_whitespace().nth(19));
    now.is_none_or(|now| now == began)
}

#[cfg(unix)]
fn is_running(process: i64) -> Option<bool> {
    let process = rustix::process::Pid::from_raw(i32::try_from(process).ok()?)?;
    match rustix::process::test_kill_process(process) {
        Ok(()) => Some(true),
        // It runs, and belongs to somebody else.
        Err(rustix::io::Errno::PERM) => Some(true),
        Err(_) => Some(false),
    }
}

#[cfg(not(unix))]
fn is_running(_: i64) -> Option<bool> {
    None
}

pub(super) fn read(path: &Path) -> Result<Story> {
    let mut lines = Vec::new();
    each_line(open(path)?, |line| lines.push(line)).map_err(StoreError::io(path))?;
    let mut story =
        Story { cwd: lines.iter().find_map(|l| text(l, "cwd")).map(PathBuf::from), ..Story::default() };
    let mut answer: Option<String> = None;
    let mut at = 0;
    for i in conversation(&lines) {
        let line = &lines[i];
        at = text(line, "timestamp").and_then(time).unwrap_or(at);
        match text(line, "type") {
            Some("assistant") => {
                let id = line.pointer("/message/id").and_then(Value::as_str).map(str::to_owned);
                let goes_on = id.is_some() && id == answer;
                add_answer(&mut story, at, line, goes_on);
                answer = id;
            }
            Some("user") => {
                answer = None;
                add_user(&mut story, at, line);
            }
            Some("system") => add_system(&mut story, at, line),
            _ => {}
        }
    }
    for line in &lines {
        let known = [
            "user",
            "assistant",
            "system",
            "attachment",
            "summary",
            "custom-title",
            "ai-title",
            "last-prompt",
            "mode",
            "permission-mode",
            "queue-operation",
            "file-history-snapshot",
            "file-history-delta",
            "agent-name",
            "agent-color",
            "agent-setting",
            "tag",
            "pr-link",
            "cost-state",
            "call-started",
            "tools-used",
            "progress",
            "worktree-state",
        ];
        match text(line, "type") {
            // What the program notes about its own requests has no meaning for anybody else.
            Some(kind)
                if known.contains(&kind) || kind.starts_with("api-request") || kind.ends_with("-latch") => {}
            Some(kind) => story.unknown(at, &format!("Claude Code: {kind}"), line),
            None => {}
        }
    }
    Ok(story)
}

/// The lines of the conversation as it is now, in order. Every line points to the one before
/// it; what was rewound is on another branch.
fn conversation(lines: &[Value]) -> Vec<usize> {
    let place: HashMap<&str, usize> =
        lines.iter().enumerate().filter_map(|(i, line)| Some((text(line, "uuid")?, i))).collect();
    let talks = |line: &Value| {
        matches!(text(line, "type"), Some("user" | "assistant")) && !is_true(line, "isSidechain")
    };
    let mut on_it = HashSet::new();
    let mut at = lines.iter().rposition(|line| talks(line) && line.get("uuid").is_some());
    while let Some(i) = at.filter(|i| on_it.insert(*i)) {
        // Before a compaction the way goes on under another name.
        let before = text(&lines[i], "parentUuid").or_else(|| text(&lines[i], "logicalParentUuid"));
        at = before.and_then(|id| place.get(id).copied());
    }
    // Several calls of one answer are neighbours on the tree, and only one of them is on the
    // way back. The others, and all results, belong to it as well.
    let answers: HashSet<&str> =
        on_it.iter().filter_map(|&i| lines[i].pointer("/message/id").and_then(Value::as_str)).collect();
    for (i, line) in lines.iter().enumerate().filter(|(_, line)| talks(line)) {
        if line.pointer("/message/id").and_then(Value::as_str).is_some_and(|id| answers.contains(id)) {
            on_it.insert(i);
        }
    }
    let blocks =
        |i: usize| lines[i].pointer("/message/content").and_then(Value::as_array).into_iter().flatten();
    let calls: HashSet<&str> =
        on_it.iter().flat_map(|&i| blocks(i)).filter_map(|block| text(block, "id")).collect();
    let mut answered: HashSet<&str> =
        on_it.iter().flat_map(|&i| blocks(i)).filter_map(|block| text(block, "tool_use_id")).collect();
    for i in (0..lines.len()).filter(|&i| talks(&lines[i])) {
        let id = blocks(i).find_map(|block| text(block, "tool_use_id"));
        if let Some(id) = id.filter(|id| calls.contains(id) && !answered.contains(id)) {
            answered.insert(id);
            on_it.insert(i);
        }
    }
    let mut on_it: Vec<usize> = on_it.into_iter().collect();
    on_it.sort_unstable();
    on_it
}

fn add_answer(story: &mut Story, at: u64, line: &Value, goes_on: bool) {
    let Some(message) = line.get("message") else { return };
    let blocks = message.get("content").and_then(Value::as_array).cloned().unwrap_or_default();
    if is_true(line, "isApiErrorMessage") {
        let said = blocks.iter().find_map(|block| text(block, "text")).unwrap_or_default();
        story.add_note(at, format!("[Claude Code] {said}"));
        story.stopped = Some(stopped_by(text(line, "error").unwrap_or_default(), said));
        return;
    }
    let model = text(message, "model").filter(|model| !model.starts_with('<'));
    if let Some(model) = model {
        story.model = Some(model.to_owned());
    }
    let mut parts = Vec::new();
    for block in &blocks {
        match text(block, "type") {
            Some("text") => parts.push(Part::Text { text: text(block, "text").unwrap_or_default().into() }),
            // The signature is only good for the account and model it was made for.
            Some("thinking") => {
                let text = text(block, "thinking").unwrap_or_default();
                if !text.is_empty() {
                    parts.push(Part::Reasoning { text: text.into(), opaque: None });
                }
            }
            Some("redacted_thinking") => {}
            Some("tool_use" | "server_tool_use") => parts.push(Part::ToolCall(our_call(
                text(block, "id").unwrap_or_default(),
                text(block, "name").unwrap_or_default(),
                block.get("input").cloned().unwrap_or_default(),
            ))),
            _ => {
                story.unknown += 1;
                parts.push(Part::Text { text: block.to_string() });
            }
        }
    }
    story.say(at, Role::Assistant, parts, goes_on);
}

fn add_user(story: &mut Story, at: u64, line: &Value) {
    let Some(content) = line.pointer("/message/content") else { return };
    let blocks = match content {
        Value::String(text) => vec![serde_json::json!({"type": "text", "text": text})],
        Value::Array(blocks) => blocks.clone(),
        _ => return,
    };
    if is_true(line, "isCompactSummary") {
        let summary: Vec<&str> = blocks.iter().filter_map(|block| text(block, "text")).collect();
        return story.add(at, Step::Summary(summary.join("\n")));
    }
    let mut results = Vec::new();
    let mut parts = Vec::new();
    let mut interrupted = false;
    for block in &blocks {
        match text(block, "type") {
            Some("text") => {
                let said = text(block, "text").unwrap_or_default();
                if said.starts_with("[Request interrupted by user") {
                    story.add_note(at, said.into());
                    interrupted = true;
                } else if is_true(line, "isMeta") {
                    story.add_note(at, said.into());
                } else {
                    parts.push(Part::Text { text: said.into() });
                }
            }
            Some("image") => parts.extend(picture_of(block)),
            Some("tool_result") => results.push(Part::ToolResult(result_of(block))),
            _ => {
                story.unknown += 1;
                parts.push(Part::Text { text: block.to_string() });
            }
        }
    }
    // The words that say that it was interrupted come after the results it cut off.
    let interrupted = interrupted && parts.is_empty();
    story.say(at, Role::Tool, results, true);
    story.say(at, Role::User, parts, false);
    if interrupted {
        story.stopped = Some(Stopped::Interrupted);
    }
}

fn picture_of(block: &Value) -> Option<Part> {
    let source = block.get("source")?;
    Some(Part::Image { media_type: text(source, "media_type")?.into(), data: text(source, "data")?.into() })
}

fn result_of(block: &Value) -> ToolResult {
    let content = match block.get("content") {
        Some(Value::String(text)) => vec![ToolContent::Text { text: text.clone() }],
        Some(Value::Array(blocks)) => blocks
            .iter()
            .map(|block| match (text(block, "type"), picture_of(block)) {
                (Some("text"), _) => {
                    ToolContent::Text { text: text(block, "text").unwrap_or_default().into() }
                }
                (_, Some(Part::Image { media_type, data })) => ToolContent::Image { media_type, data },
                _ => ToolContent::Text { text: block.to_string() },
            })
            .collect(),
        _ => Vec::new(),
    };
    ToolResult {
        call_id: text(block, "tool_use_id").unwrap_or_default().into(),
        content,
        is_error: is_true(block, "is_error"),
    }
}

fn add_system(story: &mut Story, at: u64, line: &Value) {
    match text(line, "subtype") {
        Some("api_error") => {
            let error = line.get("error").cloned().unwrap_or_default();
            let said = error
                .pointer("/error/message")
                .or(error.get("message"))
                .and_then(Value::as_str)
                .unwrap_or_default();
            let kind =
                error.pointer("/error/type").or(error.get("type")).and_then(Value::as_str).unwrap_or("error");
            // It is tried again. Only when nothing follows was it the end.
            story.stopped = Some(stopped_by(kind, said));
        }
        Some("informational" | "local_command") => {
            if let Some(said) = text(line, "content") {
                story.add_note(at, said.into());
            }
        }
        _ => {}
    }
}
