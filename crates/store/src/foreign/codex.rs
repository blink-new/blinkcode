//! `sessions/YYYY/MM/DD/rollout-<time>-<id>.jsonl`, also compressed: items of the Responses
//! API and events, each in an envelope. Read from the public source (Apache-2.0),
//! `codex-rs/protocol` and `codex-rs/rollout`.

use std::{
    collections::HashMap,
    fs::File,
    io::{BufRead, BufReader, Read},
    path::{Path, PathBuf},
};

use blinkcode_protocol::{Part, Role, ToolContent, ToolResult};
use serde_json::{Value, json};

use super::{
    Agent, ForeignSession, MOST_FILES, Stopped, Wanted, belongs, each_line, ends, newest, open,
    story::{Step, Story, our_call, picture, stopped_by},
    text, time,
};
use crate::{Result, StoreError};

pub(super) fn sessions(home: &Path, project: Option<&Wanted>, limit: usize) -> Vec<ForeignSession> {
    let named = |name: &str| {
        name.starts_with("rollout-") && (name.ends_with(".jsonl") || name.ends_with(".jsonl.zst"))
    };
    let names = names(home);
    newest(&home.join("sessions"), 3, &named)
        .into_iter()
        // The folder it ran in is in the first line. With years of files, reading more of each
        // would take minutes.
        .take(MOST_FILES)
        .filter(|(_, path)| project.is_none() || belongs(folder_of(path).as_deref(), project))
        .filter_map(|(used_at, path)| describe(path, used_at, &names))
        .filter(|session| belongs(session.cwd.as_deref(), project))
        .take(limit)
        .collect()
}

fn folder_of(path: &Path) -> Option<PathBuf> {
    let mut first = Vec::new();
    BufReader::new(lines_of(path).ok()?.take(1 << 20)).read_until(b'\n', &mut first).ok()?;
    let line: Value = serde_json::from_slice(&first).ok()?;
    line.pointer("/payload/cwd").and_then(Value::as_str).map(PathBuf::from)
}

/// The names people gave, the last one for each session.
fn names(home: &Path) -> HashMap<String, String> {
    let mut names = HashMap::new();
    if let Ok(file) = open(&home.join("session_index.jsonl")) {
        let _ = each_line(file, |line| {
            if let (Some(id), Some(name)) = (text(&line, "id"), text(&line, "thread_name")) {
                names.insert(id.to_owned(), name.to_owned());
            }
        });
    }
    names
}

fn lines_of(path: &Path) -> Result<Box<dyn Read>> {
    let file: File = open(path)?;
    if path.extension().is_some_and(|e| e == "zst") {
        return Ok(Box::new(zstd::stream::read::Decoder::new(file).map_err(StoreError::io(path))?));
    }
    Ok(Box::new(file))
}

fn describe(path: PathBuf, used_at: u64, names: &HashMap<String, String>) -> Option<ForeignSession> {
    let lines = if path.extension().is_some_and(|e| e == "zst") {
        let mut lines = Vec::new();
        each_line(lines_of(&path).ok()?.take(1 << 20), |line| lines.push(line)).ok()?;
        lines
    } else {
        // The first line holds all instructions, and can be long.
        ends(&path, 512 * 1024, 0)?
    };
    let about = lines.iter().find(|line| text(line, "type") == Some("session_meta"))?.get("payload")?;
    // A subagent's own file is a part of another session.
    if about.pointer("/source/subagent").is_some() {
        return None;
    }
    let id = text(about, "id")?.to_owned();
    let first_prompt = lines.iter().find_map(|line| {
        let item = line.get("payload")?;
        let from_person = text(line, "type") == Some("response_item") && text(item, "role") == Some("user");
        from_person.then(|| content_of(item)).into_iter().flatten().find_map(|part| match part {
            Part::Text { text } => Some(text),
            _ => None,
        })
    });
    let title = names.get(&id).cloned().or(first_prompt)?;
    Some(ForeignSession {
        agent: Agent::Codex,
        id,
        title,
        cwd: text(about, "cwd").map(PathBuf::from),
        used_at,
        path,
    })
}

/// Whether a running program writes it: that one holds a lock of the system. Taking a shared
/// lock for a moment shows it and changes nothing.
pub(super) fn is_open(home: &Path, id: &str) -> Option<bool> {
    let locks = home.join("thread-writer-locks");
    if !locks.is_dir() {
        // An older version, which has no locks.
        return None;
    }
    let Ok(file) = open(&locks.join(format!("{id}.lock"))) else { return Some(false) };
    match file.try_lock_shared() {
        Ok(()) => Some(false),
        Err(std::fs::TryLockError::WouldBlock) => Some(true),
        Err(std::fs::TryLockError::Error(_)) => None,
    }
}

pub(super) fn read(path: &Path) -> Result<Story> {
    let mut story = Story::default();
    let mut at = 0;
    read_into(&mut story, &mut at, path, u64::MAX, 0)?;
    Ok(story)
}

fn read_into(story: &mut Story, at: &mut u64, path: &Path, bytes: u64, depth: usize) -> Result<()> {
    let mut lines = Vec::new();
    each_line(lines_of(path)?.take(bytes), |line| lines.push(line)).map_err(StoreError::io(path))?;
    let mut first = true;
    for line in &lines {
        *at = text(line, "timestamp").and_then(time).unwrap_or(*at);
        let nothing = Value::Null;
        let payload = line.get("payload").unwrap_or(&nothing);
        match text(line, "type") {
            Some("session_meta") if first => {
                first = false;
                story.cwd = text(payload, "cwd").map(PathBuf::from);
                // It goes on from a part of another file.
                if let Some(base) = payload.get("history_base").filter(|base| base.is_object()) {
                    read_base(story, at, path, base, depth)?;
                }
            }
            Some(
                "session_meta" | "world_state" | "token_usage_record" | "inter_agent_communication_metadata",
            ) => {}
            Some("turn_context") => {
                if let Some(model) = text(payload, "model") {
                    story.model = Some(model.to_owned());
                }
            }
            Some("response_item") => add_item(story, *at, payload),
            Some("event_msg") => add_event(story, payload),
            Some("compacted") => add_summary(story, *at, payload),
            Some(kind) => story.unknown(*at, &format!("Codex: {kind}"), payload),
            None => {}
        }
    }
    Ok(())
}

fn read_base(story: &mut Story, at: &mut u64, path: &Path, base: &Value, depth: usize) -> Result<()> {
    let id = text(base, "thread_id").unwrap_or_default();
    let bytes = base.get("end_byte_offset").and_then(Value::as_u64);
    let home = path.ancestors().find(|folder| folder.file_name().is_some_and(|name| name == "sessions"));
    let named = |name: &str| name.contains(id) && name.starts_with("rollout-");
    let found = home.filter(|_| depth < 8 && !id.is_empty()).and_then(|home| newest(home, 3, &named).pop());
    match (found, bytes) {
        (Some((_, file)), Some(bytes)) => read_into(story, at, &file, bytes, depth + 1),
        _ => {
            story.add_note(*at, format!("[Codex] The beginning is in another file that is gone ({id})."));
            Ok(())
        }
    }
}

/// What takes the place of everything before it. The provider can write it so that only that provider can read it, and
/// beside it stand the person's words without any answer. Then what was before says more, and it is still there.
fn add_summary(story: &mut Story, at: u64, compacted: &Value) {
    if let Some(said) = text(compacted, "message").filter(|said| !said.trim().is_empty()) {
        return story.add(at, Step::Summary(said.to_owned()));
    }
    let kept = || compacted.get("replacement_history").and_then(Value::as_array).into_iter().flatten();
    let is_sealed = kept().any(|item| {
        matches!(text(item, "type"), Some("compaction" | "compaction_summary" | "context_compaction"))
    });
    if is_sealed && !story.is_empty() {
        return;
    }
    // Its instructions are in there as well, and are of no use to anybody else.
    let said = kept().filter(|item| matches!(text(item, "role"), Some("user" | "assistant")));
    let said = said.flat_map(content_of).filter_map(|part| match part {
        Part::Text { text } => Some(text),
        _ => None,
    });
    let said = said.collect::<Vec<_>>().join("\n\n");
    if !said.is_empty() {
        story.add(at, Step::Summary(said));
    }
}

/// The parts of a message or of a result. What the program itself puts before a prompt is left out.
fn content_of(item: &Value) -> Vec<Part> {
    const BY_PROGRAM: [&str; 8] = [
        "<environment_context>",
        "<user_instructions>",
        "# AGENTS.md instructions",
        "<permissions",
        "<turn_aborted>",
        "<skill>",
        "<collaboration_mode>",
        "<subagent_notification>",
    ];
    let blocks = item.get("content").and_then(Value::as_array).into_iter().flatten();
    let parts = blocks.filter_map(|block| match text(block, "type") {
        Some("input_text" | "output_text" | "text") => {
            let text = text(block, "text")?;
            (!BY_PROGRAM.iter().any(|start| text.trim_start().starts_with(start)))
                .then(|| Part::Text { text: text.into() })
        }
        Some("input_image") => picture(text(block, "image_url")?),
        _ => Some(Part::Text { text: block.to_string() }),
    });
    parts.collect()
}

fn add_item(story: &mut Story, at: u64, item: &Value) {
    let input = |name: &str| {
        let written = text(item, name).unwrap_or_default();
        serde_json::from_str::<Value>(written).unwrap_or_else(|_| json!({ "input": written }))
    };
    let id = text(item, "call_id").or(text(item, "id")).unwrap_or_default();
    // Tools of servers have a space of names of their own.
    let name = match (text(item, "namespace"), text(item, "name").unwrap_or_default()) {
        (Some(space), name) if !space.is_empty() => {
            format!("{space}{}{name}", if space.ends_with("__") { "" } else { "__" })
        }
        (_, name) => name.to_owned(),
    };
    // Everything the model says until a result comes back is one message.
    let mut answer = |part: Part| story.say(at, Role::Assistant, vec![part], true);
    match text(item, "type") {
        Some("message") => match text(item, "role") {
            Some("assistant") => content_of(item).into_iter().for_each(answer),
            Some("user") => story.say(at, Role::User, content_of(item), false),
            // Instructions of the program, which has its own here.
            _ => {}
        },
        Some("reasoning") => {
            let list = |name: &str| item.get(name).and_then(Value::as_array).into_iter().flatten();
            let said: Vec<&str> =
                list("summary").chain(list("content")).filter_map(|one| text(one, "text")).collect();
            if !said.is_empty() {
                answer(Part::Reasoning { text: said.join("\n\n"), opaque: None });
            }
        }
        Some("function_call") => answer(Part::ToolCall(our_call(id, &name, input("arguments")))),
        Some("custom_tool_call") => {
            answer(Part::ToolCall(our_call(
                id,
                &name,
                json!({ "input": text(item, "input").unwrap_or_default() }),
            )));
        }
        Some("local_shell_call") => {
            let command = item.pointer("/action/command").cloned().unwrap_or_default();
            answer(Part::ToolCall(our_call(id, "local_shell", json!({ "command": command }))));
        }
        Some("function_call_output" | "custom_tool_call_output") => {
            let result = result_of(id, item.get("output").unwrap_or(&Value::Null));
            story.say(at, Role::Tool, vec![Part::ToolResult(result)], true);
        }
        Some("web_search_call") => {
            let query = item.pointer("/action/query").and_then(Value::as_str).unwrap_or_default();
            story.add_note(at, format!("[Codex] Searched the web: {query}"));
        }
        // Encrypted for its own service, or about tools that are not here.
        Some(
            "compaction" | "compaction_summary" | "context_compaction" | "additional_tools"
            | "tool_search_call" | "tool_search_output" | "ghost_snapshot",
        ) => {}
        Some(kind) => story.unknown(at, &format!("Codex: {kind}"), item),
        None => {}
    }
}

fn result_of(id: &str, output: &Value) -> ToolResult {
    let mut failed = false;
    let mut content = Vec::new();
    match output {
        Value::String(written) => {
            // Older versions put the exit code and the output into JSON inside the text.
            let inside = serde_json::from_str::<Value>(written)
                .ok()
                .filter(|v| v.get("output").is_some_and(Value::is_string));
            let code = inside.as_ref().and_then(|v| v.pointer("/metadata/exit_code")?.as_i64());
            let said = inside.as_ref().and_then(|v| text(v, "output")).unwrap_or(written);
            failed = code.or_else(|| exit_code(said)).is_some_and(|code| code != 0);
            content.push(ToolContent::Text { text: said.into() });
        }
        Value::Array(blocks) => {
            // The first block is about the script, and what it printed is in those after it.
            let about = blocks.first().and_then(|block| text(block, "text")).unwrap_or_default();
            failed = about.strip_prefix("Script failed\n").is_some_and(|more| more.starts_with("Wall time "));
            for block in blocks {
                content.push(match (text(block, "text"), text(block, "image_url").and_then(picture)) {
                    (Some(text), _) => ToolContent::Text { text: text.into() },
                    (_, Some(Part::Image { media_type, data })) => ToolContent::Image { media_type, data },
                    _ => ToolContent::Text { text: block.to_string() },
                });
            }
        }
        Value::Object(fields) => {
            failed = fields.get("success") == Some(&Value::Bool(false));
            let said = fields
                .get("content")
                .and_then(Value::as_str)
                .map_or_else(|| output.to_string(), str::to_owned);
            content.push(ToolContent::Text { text: said });
        }
        _ => {}
    }
    ToolResult { call_id: id.into(), content, is_error: failed }
}

/// `Exit code: 1` or `Process exited with code 1` in the first lines of an output.
fn exit_code(output: &str) -> Option<i64> {
    let starts = ["Exit code: ", "Process exited with code "];
    let line =
        output.lines().take(6).find_map(|line| starts.iter().find_map(|start| line.strip_prefix(start)))?;
    line.trim().parse().ok()
}

fn add_event(story: &mut Story, event: &Value) {
    let error = |error: &Value| {
        let kind = match error.get("codex_error_info") {
            Some(Value::String(kind)) => kind.clone(),
            Some(Value::Object(kind)) => kind.keys().next().cloned().unwrap_or_default(),
            _ => String::new(),
        };
        stopped_by(&kind, text(error, "message").unwrap_or_default())
    };
    match text(event, "type") {
        Some("thread_rolled_back") => {
            let turns = event.get("num_turns").and_then(Value::as_u64).unwrap_or(0);
            story.drop_turns(turns as usize);
        }
        Some("turn_aborted") => {
            let because = event.get("error").filter(|e| e.is_object()).map(error);
            story.stopped = Some(because.unwrap_or_else(|| match text(event, "reason") {
                Some("budget_limited") => Stopped::UsageLimit,
                _ => Stopped::Interrupted,
            }));
        }
        Some("task_complete" | "turn_complete") => {
            story.stopped =
                Some(event.get("error").filter(|e| e.is_object()).map_or(Stopped::Finished, error));
        }
        // Also what a patch inside a command changed, which the call itself doesn't tell.
        Some("item_completed")
            if event.pointer("/item/type").and_then(Value::as_str) == Some("FileChange") =>
        {
            let changes = event.pointer("/item/changes").and_then(Value::as_object);
            if event.pointer("/item/status").and_then(Value::as_str) == Some("completed") {
                let at = story.steps.len();
                let files = changes.into_iter().flat_map(|files| files.keys());
                story.changed.extend(files.map(|path| (at, PathBuf::from(path))));
            }
        }
        Some("error") => story.stopped = Some(error(event)),
        Some("task_started" | "turn_started") => story.stopped = None,
        // The others repeat what the items say, for the screen.
        _ => {}
    }
}
