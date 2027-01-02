//! Sessions of other agents. Every file here is made up; none comes from a real program.

#![allow(clippy::unwrap_used, clippy::print_stdout, reason = "a panic is a failed test")]

mod common;

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    time::SystemTime,
};

use blinkcode_protocol::{EventBody, Message, Part, TodoStatus, TurnOutcome};
use blinkcode_store::{
    ListQuery,
    foreign::{Agent, ForeignSession, Homes, Stopped},
};
use common::*;
use serde_json::{Value, json};

fn write(path: &Path, lines: &[Value]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let text: String = lines.iter().map(|line| format!("{line}\n")).collect();
    fs::write(path, text).unwrap();
}

/// Everything below a folder: names, bytes and times.
fn picture(root: &Path) -> BTreeMap<PathBuf, (Vec<u8>, SystemTime)> {
    let mut all = BTreeMap::new();
    let mut open = vec![root.to_path_buf()];
    while let Some(folder) = open.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                open.push(path);
            } else {
                all.insert(
                    path.clone(),
                    (fs::read(&path).unwrap_or_default(), fs::metadata(&path).unwrap().modified().unwrap()),
                );
            }
        }
    }
    all
}

/// The conversation, one line for each part.
fn said(messages: &[Message]) -> Vec<String> {
    let part = |part: &Part| match part {
        Part::Text { text } => text.clone(),
        Part::Reasoning { text, opaque: None } => format!("({text})"),
        Part::ToolCall(call) => format!("{} {} {}", call.id, call.name, call.arguments),
        Part::ToolResult(result) => {
            format!("{} {}{}", result.call_id, if result.is_error { "failed: " } else { "" }, text_of(result))
        }
        Part::Image { media_type, data } => format!("{media_type} {data}"),
        other => format!("{other:?}"),
    };
    messages.iter().flat_map(|m| m.parts.iter().map(move |p| format!("{:?}: {}", m.role, part(p)))).collect()
}

struct Case {
    place: Place,
    homes: Homes,
}

impl Case {
    fn new() -> Self {
        let place = Place::new();
        let home = |name: &str| Some(place.dir.path().join(name));
        let homes = Homes {
            claude_code: home("claude"),
            codex: home("codex"),
            opencode: home("opencode"),
            scratch: None,
        };
        for home in [&homes.claude_code, &homes.codex, &homes.opencode].into_iter().flatten() {
            fs::create_dir(home).unwrap();
        }
        Self { place, homes }
    }

    fn cwd(&self) -> String {
        self.place.project.to_str().unwrap().to_owned()
    }

    fn only(&self) -> ForeignSession {
        let mut all = self.homes.sessions(Some(&self.place.project), 10);
        assert_eq!(all.len(), 1, "{all:?}");
        all.remove(0)
    }

    /// Bring it in, check that the original did not change, and give back the conversation.
    fn import(&self, session: &ForeignSession) -> (Vec<String>, blinkcode_store::foreign::ImportReport) {
        let before = picture(
            self.place
                .dir
                .path()
                .join(match session.agent {
                    Agent::ClaudeCode => "claude",
                    Agent::Codex => "codex",
                    Agent::OpenCode => "opencode",
                })
                .as_path(),
        );
        let (ours, report) =
            self.place.store.import(session, new_in(&self.place.project), &|text| text.to_owned()).unwrap();
        let folder = session.path.ancestors().find(|p| p.parent() == Some(self.place.dir.path())).unwrap();
        assert!(picture(folder) == before, "the original was touched");
        let reader = ours.reader().unwrap();
        assert!(reader.records(0..reader.len()).unwrap().iter().all(|r| r.known().is_some()));
        let state = reader.replay(None).unwrap();
        assert!(state.interrupted.is_empty() || !state.messages.is_empty());
        // And it goes on.
        assert!(add(&ours, user("go on")) > 1);
        let mut messages = said(&state.messages);
        if let Some(summary) = state.summary {
            messages.insert(0, format!("Summary: {summary}"));
        }
        (messages, report)
    }
}

fn claude_line(cwd: &str, uuid: &str, parent: Option<&str>, minute: u32, rest: Value) -> Value {
    let mut line = json!({
        "parentUuid": parent, "isSidechain": false, "uuid": uuid, "cwd": cwd, "sessionId": "c-1", "version": "9.9.9",
        "timestamp": format!("2026-12-30T10:{minute:02}:00.000Z"),
    });
    for (name, value) in rest.as_object().unwrap() {
        line[name] = value.clone();
    }
    line
}

fn claude_says(id: &str, block: Value) -> Value {
    let usage = json!({"input_tokens": 5, "cache_read_input_tokens": 100, "cache_creation_input_tokens": 10, "output_tokens": 7});
    json!({"type": "assistant", "message": {"id": id, "role": "assistant", "model": "claude-test", "content": [block], "usage": usage}})
}

fn claude_result(id: &str, text: &str, failed: bool) -> Value {
    json!({"type": "user", "toolUseResult": {"x": 1}, "message": {"role": "user", "content": [
        {"type": "tool_result", "tool_use_id": id, "content": [{"type": "text", "text": text}], "is_error": failed}]}})
}

/// Some models count the ids of their calls from the start in every answer. Each result belongs to the call right
/// before it.
#[test]
fn calls_with_the_same_id_keep_their_own_results() {
    let case = Case::new();
    let cwd = case.cwd();
    let line = |uuid, parent, minute, rest| claude_line(&cwd, uuid, parent, minute, rest);
    let folder: String = cwd.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    let path = case.homes.claude_code.clone().unwrap().join("projects").join(folder).join("c-1.jsonl");
    let edit = |file: &str| {
        let input = json!({"file_path": file, "old_string": "a", "new_string": "b"});
        json!({"type": "tool_use", "id": "call_0", "name": "Edit", "input": input})
    };
    let test = json!({"type": "tool_use", "id": "call_0", "name": "Bash", "input": {"command": "make test"}});
    let go = json!({"type": "user", "message": {"role": "user", "content": "fix it"}});
    let lines = [
        line("u1", None, 0, go),
        line("a1", Some("u1"), 1, claude_says("m1", edit("/p/fails.rs"))),
        line("r1", Some("a1"), 1, claude_result("call_0", "not found", true)),
        line("a2", Some("r1"), 2, claude_says("m2", edit("/p/works.rs"))),
        line("r2", Some("a2"), 2, claude_result("call_0", "done", false)),
        line("a3", Some("r2"), 3, claude_says("m3", test)),
        line("r3", Some("a3"), 3, claude_result("call_0", "2 tests failed", true)),
        line("a4", Some("r3"), 4, claude_says("m4", edit("/p/last.rs"))),
        line("r4", Some("a4"), 4, claude_result("call_0", "done", false)),
    ];
    write(&path, &lines);
    let summary = case.homes.summary(&case.only()).unwrap();
    assert_eq!(summary.edited, [PathBuf::from("/p/works.rs"), PathBuf::from("/p/last.rs")]);
    assert_eq!(summary.last_failure.as_deref(), Some("make test: 2 tests failed"));
}

/// CX-115: calls side by side, a rewound branch, a subagent, notes of the program, a limit.
#[test]
fn a_claude_code_session_goes_on_here() {
    let case = Case::new();
    let cwd = case.cwd();
    let line = |uuid, parent, minute, rest| claude_line(&cwd, uuid, parent, minute, rest);
    let prompt = |text: &str| json!({"type": "user", "message": {"role": "user", "content": text}});
    let folder: String = cwd.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    let path = case.homes.claude_code.clone().unwrap().join("projects").join(folder).join("c-1.jsonl");
    let mut lines = vec![
        json!({"type": "mode", "mode": "normal", "sessionId": "c-1"}),
        line("u1", None, 0, prompt("fix the login\nplease, it is broken")),
        line(
            "x1",
            Some("u1"),
            1,
            claude_says("m0", json!({"type": "text", "text": "a branch that was rewound"})),
        ),
        line(
            "a1",
            Some("u1"),
            2,
            claude_says("m1", json!({"type": "thinking", "thinking": "hm", "signature": "s"})),
        ),
        line("a2", Some("a1"), 2, claude_says("m1", json!({"type": "text", "text": "I look."}))),
        line(
            "a3",
            Some("a2"),
            2,
            claude_says(
                "m1",
                json!({"type": "tool_use", "id": "t1", "name": "Edit", "input": {"file_path": "/p/a.rs", "old_string": "a", "new_string": "b"}}),
            ),
        ),
        line(
            "a4",
            Some("a3"),
            2,
            claude_says(
                "m1",
                json!({"type": "tool_use", "id": "t2", "name": "Bash", "input": {"command": "make test"}}),
            ),
        ),
        line("r1", Some("a3"), 3, claude_result("t1", "done", false)),
        line("r2", Some("a4"), 3, claude_result("t2", "2 tests failed\nin auth", true)),
        line(
            "s1",
            Some("r2"),
            3,
            json!({"type": "assistant", "isSidechain": true, "message": {"id": "ms", "content": [{"type": "text", "text": "subagent"}]}}),
        ),
        line("n1", Some("r2"), 3, json!({"type": "attachment", "attachment": {"type": "reminder"}})),
        line(
            "m1",
            Some("n1"),
            3,
            json!({"type": "user", "isMeta": true, "message": {"role": "user", "content": "a caveat"}}),
        ),
        line(
            "a5",
            Some("m1"),
            4,
            claude_says(
                "m2",
                json!({"type": "tool_use", "id": "t3", "name": "TodoWrite", "input": {"todos": [
            {"content": "find it", "status": "completed", "activeForm": "x"}, {"content": "fix it", "status": "in_progress"}, {"content": "test it", "status": "pending"}]}}),
            ),
        ),
        line("r3", Some("a5"), 4, claude_result("t3", "ok", false)),
        line("u2", Some("r3"), 5, prompt("go on")),
        json!({"type": "custom-title", "customTitle": "Login\u{1b}[2J work", "sessionId": "c-1"}),
        json!({"type": "from-the-future", "sessionId": "c-1", "news": [1, 2]}),
        line(
            "e1",
            Some("u2"),
            6,
            json!({"type": "assistant", "isApiErrorMessage": true, "error": "rate_limit", "message": {"id": "e", "model": "<synthetic>", "content": [{"type": "text", "text": "Usage limit reached, resets at 6pm"}]}}),
        ),
    ];
    write(&path, &lines);
    fs::write(path.with_file_name("agent-7.jsonl"), "{}\n").unwrap();
    fs::write(path.with_file_name("empty.jsonl"), "").unwrap();

    let session = case.only();
    assert_eq!(
        (session.agent, session.id.as_str(), session.title.as_str()),
        (Agent::ClaudeCode, "c-1", "Login[2J work")
    );
    let summary = case.homes.summary(&session).unwrap();
    assert_eq!(summary.task, "fix the login\nplease, it is broken", "not \"go on\"");
    assert_eq!(summary.prompts.len(), 2);
    assert_eq!(
        summary.steps.iter().map(|s| s.status).collect::<Vec<_>>(),
        [TodoStatus::Done, TodoStatus::InProgress, TodoStatus::Pending]
    );
    assert_eq!(summary.edited, [PathBuf::from("/p/a.rs")]);
    assert_eq!(summary.last_failure.as_deref(), Some("make test: 2 tests failed in auth"));
    assert_eq!((summary.stopped.clone(), summary.stopped_at), (Stopped::UsageLimit, 1_798_625_160_000));
    assert_eq!((summary.model.as_deref(), summary.still_open), (Some("claude-test"), None));
    assert!((30..200).contains(&summary.tokens), "{}", summary.tokens);
    let offer = summary.takeover(&session, "deepseek".into(), "core.blink.new".into(), None);
    assert_eq!((offer.agent.as_str(), offer.steps, offer.files_changed), ("Claude Code", Some((1, 3)), 1));
    assert_eq!(offer.stopped_because.as_deref(), Some("at its usage limit"));

    let (messages, report) = case.import(&session);
    assert_eq!(
        messages,
        [
            "User: fix the login\nplease, it is broken",
            "Assistant: (hm)",
            "Assistant: I look.",
            r#"Assistant: t1 Edit {"file_path":"/p/a.rs","old_string":"a","new_string":"b"}"#,
            r#"Assistant: t2 Bash {"command":"make test"}"#,
            "Tool: t1 done",
            "Tool: t2 failed: 2 tests failed\nin auth",
            messages[7].as_str(),
            "Tool: t3 ok",
            "User: go on",
        ]
    );
    assert_eq!((report.tool_calls, report.unknown, report.known_already), (3, 1, false));

    // The same again is the same session; one that has grown is a new one.
    case.place.store.refresh_index().unwrap();
    let count = || case.place.store.list(&ListQuery::default()).unwrap().sessions.len();
    let (again, report) =
        case.place.store.import(&session, new_in(&case.place.project), &|text| text.to_owned()).unwrap();
    assert!(report.known_already);
    drop(again);
    assert_eq!(count(), 1);
    let listed = &case.place.store.list(&ListQuery::default()).unwrap().sessions[0];
    assert_eq!(
        (listed.imported_from.as_deref(), listed.title.as_str()),
        (Some("claude-code"), "Login[2J work")
    );

    // Its program is still running, which is this one.
    let running = case.homes.claude_code.clone().unwrap().join("sessions");
    fs::create_dir(&running).unwrap();
    assert_eq!(case.homes.summary(&session).unwrap().still_open, Some(false));
    fs::write(running.join("1.json"), json!({"pid": std::process::id(), "sessionId": "c-1"}).to_string())
        .unwrap();
    let open = case.homes.summary(&session).unwrap().still_open;
    assert_eq!(open, if cfg!(unix) { Some(true) } else { None });

    // Interrupted in the middle of a command.
    lines.truncate(9);
    lines.push(claude_line(&cwd, "i", Some("r2"), 4, json!({"type": "user", "message": {"role": "user", "content": [{"type": "text", "text": "[Request interrupted by user for tool use]"}]}})));
    write(&path, &lines);
    let session = case.only();
    assert_eq!(case.homes.summary(&session).unwrap().stopped, Stopped::Interrupted);
    let (ours, _) =
        case.place.store.import(&session, new_in(&case.place.project), &|text| text.to_owned()).unwrap();
    let reader = ours.reader().unwrap();
    let end = reader.records(0..reader.len()).unwrap().into_iter().rev().find_map(|r| match r.known() {
        Some(EventBody::TurnFinished { outcome, .. }) => Some(*outcome),
        _ => None,
    });
    assert_eq!(end, Some(TurnOutcome::Interrupted));
    // Cut off without a word.
    lines.truncate(8);
    write(&path, &lines);
    assert_eq!(case.homes.summary(&case.only()).unwrap().stopped, Stopped::Unknown);
}

#[test]
fn a_compacted_claude_code_session_starts_with_its_summary() {
    let case = Case::new();
    let cwd = case.cwd();
    let line = |uuid, parent, minute, rest| claude_line(&cwd, uuid, parent, minute, rest);
    let path = case.homes.claude_code.clone().unwrap().join("projects/x/c-1.jsonl");
    let mut boundary =
        line("b", None, 2, json!({"type": "system", "subtype": "compact_boundary", "content": "x"}));
    boundary["logicalParentUuid"] = "a1".into();
    write(
        &path,
        &[
            line(
                "u1",
                None,
                0,
                json!({"type": "user", "message": {"role": "user", "content": "the old question"}}),
            ),
            line("a1", Some("u1"), 1, claude_says("m1", json!({"type": "text", "text": "the old answer"}))),
            boundary,
            line(
                "s",
                Some("b"),
                2,
                json!({"type": "user", "isCompactSummary": true, "message": {"role": "user", "content": "what happened so far"}}),
            ),
            line(
                "u2",
                Some("s"),
                3,
                json!({"type": "user", "message": {"role": "user", "content": [
                {"type": "text", "text": "look"}, {"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": "QUJD"}}]}}),
            ),
            line("a2", Some("u2"), 4, claude_says("m2", json!({"type": "text", "text": "done"}))),
        ],
    );
    // The folder says nothing about the project here, so only the whole list has it.
    let session = case.homes.sessions(None, 10).remove(0);
    let summary = case.homes.summary(&session).unwrap();
    assert_eq!((summary.stopped, summary.prompts.len()), (Stopped::Finished, 2));
    let (messages, _) = case.import(&session);
    assert_eq!(
        messages,
        ["Summary: what happened so far", "User: look", "User: image/png QUJD", "Assistant: done"]
    );
}

fn codex(minute: u32, kind: &str, payload: Value) -> Value {
    json!({"timestamp": format!("2026-12-30T11:{minute:02}:00.000Z"), "type": kind, "payload": payload})
}

fn codex_lines(cwd: &str) -> Vec<Value> {
    let message = |role: &str, text: &str| {
        let kind = if role == "assistant" { "output_text" } else { "input_text" };
        json!({"type": "message", "role": role, "content": [{"type": kind, "text": text}]})
    };
    let item = |minute, payload| codex(minute, "response_item", payload);
    vec![
        codex(
            0,
            "session_meta",
            json!({"id": "x-1", "cwd": cwd, "cli_version": "0.0.0", "originator": "test"}),
        ),
        item(0, message("developer", "be good")),
        item(0, message("user", "<environment_context>\n  <cwd>/x</cwd>")),
        codex(0, "turn_context", json!({"model": "gpt-test", "cwd": cwd})),
        codex(0, "event_msg", json!({"type": "task_started"})),
        item(1, message("user", "add a health check to the server")),
        item(
            2,
            json!({"type": "reasoning", "summary": [{"type": "summary_text", "text": "**Plan**"}], "encrypted_content": "zzz"}),
        ),
        item(2, message("assistant", "On it.")),
        item(
            2,
            json!({"type": "function_call", "name": "shell", "call_id": "k1", "arguments": "{\"command\":[\"bash\",\"-lc\",\"ls src\"]}"}),
        ),
        item(
            2,
            json!({"type": "function_call_output", "call_id": "k1", "output": "{\"output\":\"main.rs\",\"metadata\":{\"exit_code\":0}}"}),
        ),
        item(
            3,
            json!({"type": "function_call", "name": "update_plan", "call_id": "k2", "arguments": "{\"plan\":[{\"step\":\"write\",\"status\":\"completed\"},{\"step\":\"test\",\"status\":\"pending\"}]}"}),
        ),
        item(3, json!({"type": "function_call_output", "call_id": "k2", "output": "Plan updated"})),
        item(
            4,
            json!({"type": "custom_tool_call", "name": "apply_patch", "call_id": "k3", "input": "*** Begin Patch\n*** Update File: src/main.rs\n@@\n-a\n+b\n*** Add File: src/health.rs\n+x\n*** End Patch"}),
        ),
        item(4, json!({"type": "custom_tool_call_output", "call_id": "k3", "output": "ok"})),
        item(
            5,
            json!({"type": "function_call", "name": "exec_command", "call_id": "k4", "arguments": "{\"cmd\":\"cargo test\"}"}),
        ),
        item(
            5,
            json!({"type": "function_call_output", "call_id": "k4", "output": "Chunk ID: 1\nProcess exited with code 101\nOutput:\nerror: it broke"}),
        ),
        codex(
            5,
            "event_msg",
            json!({"type": "token_count", "info": {"last_token_usage": {"input_tokens": 50, "cached_input_tokens": 40, "output_tokens": 9, "reasoning_output_tokens": 3, "total_tokens": 59}}}),
        ),
        item(5, json!({"type": "something_new", "x": 1})),
    ]
}

/// CX-197, CX-115.
#[test]
fn a_codex_session_goes_on_here() {
    let case = Case::new();
    let home = case.homes.codex.clone().unwrap();
    let path = home.join("sessions/2026/12/30/rollout-2026-12-30T11-00-00-x-1.jsonl");
    let mut lines = codex_lines(&case.cwd());
    lines.push(codex(6, "event_msg", json!({"type": "turn_aborted", "reason": "interrupted", "error": {"message": "You've hit your usage limit.", "codex_error_info": "usage_limit_exceeded"}})));
    write(&path, &lines);
    write(
        &home.join("session_index.jsonl"),
        &[json!({"id": "x-1", "thread_name": "old"}), json!({"id": "x-1", "thread_name": "Health check"})],
    );
    let mut other = codex_lines("/somewhere/else");
    other[0]["payload"]["id"] = "x-2".into();
    write(&path.with_file_name("rollout-2026-12-30T12-00-00-x-2.jsonl"), &other);
    other[0]["payload"]["source"] = json!({"subagent": "review"});
    write(&path.with_file_name("rollout-2026-12-30T12-00-00-x-3.jsonl"), &other);

    let session = case.only();
    assert_eq!((session.id.as_str(), session.title.as_str()), ("x-1", "Health check"));
    assert_eq!(case.homes.sessions(None, 10).len(), 2, "a subagent is no session of its own");
    let summary = case.homes.summary(&session).unwrap();
    assert_eq!(summary.prompts, ["add a health check to the server"]);
    assert_eq!(summary.steps.iter().map(|s| s.text.as_str()).collect::<Vec<_>>(), ["write", "test"]);
    assert_eq!(summary.edited, [PathBuf::from("src/main.rs"), PathBuf::from("src/health.rs")]);
    assert!(summary.last_failure.unwrap().starts_with("cargo test: "));
    assert_eq!((summary.stopped, summary.still_open), (Stopped::UsageLimit, None));

    let locks = home.join("thread-writer-locks");
    fs::create_dir(&locks).unwrap();
    let open = || case.homes.summary(&session).unwrap().still_open;
    assert_eq!(open(), Some(false));
    let lock = fs::File::create(locks.join("x-1.lock")).unwrap();
    assert_eq!(open(), Some(false));
    lock.try_lock().unwrap();
    assert_eq!(open(), Some(true));
    drop(lock);

    let (messages, report) = case.import(&session);
    assert_eq!(
        messages[..6],
        [
            "User: add a health check to the server",
            "Assistant: (**Plan**)",
            "Assistant: On it.",
            r#"Assistant: k1 Bash {"command":"ls src"}"#,
            "Tool: k1 main.rs",
            r#"Assistant: k2 TodoWrite {"todos":[{"step":"write","status":"completed"},{"step":"test","status":"pending"}]}"#,
        ]
    );
    assert!(messages.last().unwrap().starts_with("Tool: k4 failed: "));
    assert_eq!((report.tool_calls, report.unknown), (4, 1));

    // The same file, compressed.
    let text = fs::read(&path).unwrap();
    fs::remove_file(&path).unwrap();
    fs::write(path.with_extension("jsonl.zst"), zstd::encode_all(&text[..], 3).unwrap()).unwrap();
    let session = case.only();
    assert_eq!(case.import(&session).0, messages);
}

/// Turns taken back, a summary, and a history that begins in another file.
#[test]
fn a_codex_history_is_what_the_model_last_saw() {
    let case = Case::new();
    let folder = case.homes.codex.clone().unwrap().join("sessions/2026/12/30");
    let say = |minute, role: &str, text: &str| {
        codex(
            minute,
            "response_item",
            json!({"type": "message", "role": role, "content": [{"type": "input_text", "text": text}]}),
        )
    };
    let meta = |id: &str| codex(0, "session_meta", json!({"id": id, "cwd": case.cwd()}));
    let base = [
        meta("base"),
        say(1, "user", "first question"),
        say(1, "assistant", "first answer"),
        say(2, "user", "not taken"),
    ];
    write(&folder.join("rollout-1-base.jsonl"), &base);
    let bytes: usize = base[..3].iter().map(|line| line.to_string().len() + 1).sum();
    let mut child = meta("child");
    child["payload"]["history_base"] =
        json!({"thread_id": "base", "end_ordinal_exclusive": 3, "end_byte_offset": bytes});
    let rolled_back = codex(5, "event_msg", json!({"type": "thread_rolled_back", "num_turns": 1}));
    let done = codex(9, "event_msg", json!({"type": "task_complete", "last_agent_message": "x"}));
    let lines = [
        child,
        say(3, "user", "a wrong turn"),
        say(3, "assistant", "a wrong answer"),
        rolled_back,
        say(6, "user", "second question"),
        say(6, "assistant", "second answer"),
        done,
    ];
    let path = folder.join("rollout-2-child.jsonl");
    write(&path, &lines);
    let child = |case: &Case| case.homes.sessions(None, 10).into_iter().find(|s| s.id == "child").unwrap();
    let session = child(&case);
    assert_eq!(case.homes.summary(&session).unwrap().stopped, Stopped::Finished);
    let all = [
        "User: first question",
        "Assistant: first answer",
        "User: second question",
        "Assistant: second answer",
    ];
    assert_eq!(case.import(&session).0, all);

    let compacted = codex(
        7,
        "compacted",
        json!({"message": "", "replacement_history": [
        {"type": "message", "role": "user", "content": [{"type": "input_text", "text": "the gist"}]}]}),
    );
    write(&path, &[&lines[..6], &[compacted, say(8, "user", "third")]].concat());
    fs::remove_file(folder.join("rollout-1-base.jsonl")).unwrap();
    let session = child(&case);
    assert_eq!(case.import(&session).0, ["Summary: the gist", "User: third"]);
}

/// A provider that sums up a long conversation itself gives Codex a text that only it can read. What stands beside that in
/// the file is no summary: the person's words, without any answer, and the instructions of the program.
#[test]
fn a_summary_that_nobody_can_read_takes_the_place_of_nothing() {
    let case = Case::new();
    let path = case.homes.codex.clone().unwrap().join("sessions/2026/12/30/rollout-1-sealed.jsonl");
    let message = |role: &str, text: &str| json!({"type": "message", "role": role, "content": [{"type": "input_text", "text": text}]});
    let say = |minute, role: &str, text: &str| codex(minute, "response_item", message(role, text));
    let sealed = |minute, kept: &[&str]| {
        let mut items: Vec<Value> = kept.iter().map(|text| message("user", text)).collect();
        items.push(message("developer", "<skills_instructions>only for Codex</skills_instructions>"));
        items.push(json!({"type": "compaction", "encrypted_content": "c2VhbGVk"}));
        codex(minute, "compacted", json!({"message": "", "replacement_history": items}))
    };
    let lines = [
        codex(0, "session_meta", json!({"id": "sealed", "cwd": case.cwd()})),
        say(1, "user", "first question"),
        say(1, "assistant", "first answer"),
        sealed(2, &["first question"]),
        say(3, "user", "second question"),
        say(3, "assistant", "second answer"),
        sealed(4, &["first question", "second question"]),
        say(5, "user", "third question"),
    ];
    write(&path, &lines);
    let read = |case: &Case| case.import(&case.homes.sessions(None, 10).pop().unwrap()).0;
    let all = [
        "User: first question",
        "Assistant: first answer",
        "User: second question",
        "Assistant: second answer",
        "User: third question",
    ];
    assert_eq!(read(&case), all);

    // Nothing is before it: then the person's words are better than nothing.
    write(&path, &[&lines[..1], &lines[6..]].concat());
    assert_eq!(read(&case), ["Summary: first question\n\nsecond question", "User: third question"]);
}

/// F-0519: recorded from Codex with a GPT-6 model, which runs its tools from a script. What the script
/// says about itself is in the first block, and what went wrong in the second.
#[test]
fn a_patch_that_did_not_fit_in_codex_is_named_until_it_is_mended() {
    let case = Case::new();
    let path = case.homes.codex.clone().unwrap().join("sessions/2026/12/30/rollout-1-p-1.jsonl");
    let item = |payload| codex(2, "response_item", payload);
    let exec = |id: &str, script: &str| {
        item(json!({"type": "custom_tool_call", "name": "exec", "call_id": id, "input": script}))
    };
    let output = |id: &str, about: &str, said: &str| {
        let about = format!("{about}\nWall time 0.1 seconds\nOutput:\n");
        let blocks = json!([{"type": "input_text", "text": about}, {"type": "input_text", "text": said}]);
        item(json!({"type": "custom_tool_call_output", "call_id": id, "output": blocks}))
    };
    let file = format!("{}/f.txt", case.cwd());
    let changed = |path: &str, status: &str| {
        let item = json!({"type": "FileChange", "status": status, "changes": {path: {"type": "update"}}});
        codex(2, "event_msg", json!({"type": "item_completed", "item": item}))
    };
    let missed = format!(
        "Script error:\napply_patch verification failed: Failed to find expected lines in {file}:\nhelo"
    );
    let patch = "text(await tools.apply_patch(`*** Begin Patch\n*** Update File: f.txt\n-helo\n+hello\n*** End Patch`))";
    let prompt = json!({"type": "message", "role": "user", "content": [{"type": "input_text", "text": "mend the greeting in f.txt"}]});
    let mut lines = vec![
        codex(0, "session_meta", json!({"id": "p-1", "cwd": case.cwd()})),
        item(prompt),
        exec("c1", patch),
        changed(&file, "failed"),
        output("c1", "Script failed", &missed),
    ];
    let mut now = |more: Vec<Value>| {
        lines.extend(more);
        write(&path, &lines);
        let summary = case.homes.summary(&case.only()).unwrap();
        (summary.last_failure, summary.edited)
    };
    let named = Some("f.txt: these lines are not there: helo".to_owned());
    assert_eq!(now(vec![]), (named.clone(), vec![]));
    // It works, and only prints what a failed one says.
    let prints = "Script failed\nWall time 0.1 seconds\nOutput:\n";
    assert_eq!(
        now(vec![exec("c2", "text(`…`)"), output("c2", "Script completed", prints)]),
        (named.clone(), vec![])
    );
    let other = format!("{}/other.txt", case.cwd());
    let elsewhere =
        vec![exec("c3", patch), changed(&other, "completed"), output("c3", "Script completed", "{}")];
    assert_eq!(now(elsewhere), (named, vec![other.clone().into()]));
    let mended = vec![exec("c4", patch), changed(&file, "completed"), output("c4", "Script completed", "{}")];
    assert_eq!(now(mended), (None, vec![other.into(), file.into()]));
}

fn database(path: &Path, version_2: bool, cwd: &str) -> rusqlite::Connection {
    let db = rusqlite::Connection::open(path).unwrap();
    let _: String = db.query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0)).unwrap();
    let table = if version_2 { "session_v2" } else { "session" };
    db.execute_batch(&format!(
        "CREATE TABLE {table}(id TEXT PRIMARY KEY, parent_id TEXT, directory TEXT, title TEXT, revert TEXT, time_updated INTEGER);
         CREATE TABLE session_message(id TEXT PRIMARY KEY, session_id TEXT, type TEXT, seq INTEGER, time_created INTEGER, data TEXT);
         CREATE TABLE session_part(message_id TEXT, session_id TEXT, ordinal INTEGER, type TEXT, data TEXT);
         CREATE TABLE message(id TEXT PRIMARY KEY, session_id TEXT, time_created INTEGER, data TEXT);
         CREATE TABLE part(id TEXT PRIMARY KEY, message_id TEXT, session_id TEXT, data TEXT);"
    ))
    .unwrap();
    let insert = format!("INSERT INTO {table} VALUES (?1, ?2, ?3, ?4, NULL, 1798630000000)");
    db.execute(&insert, rusqlite::params!["ses_1", None::<String>, cwd, "Dark mode"]).unwrap();
    db.execute(&insert, rusqlite::params!["ses_2", "ses_1", cwd, "a subagent"]).unwrap();
    db
}

fn new_messages() -> Vec<(&'static str, Value)> {
    vec![
        ("model-switched", json!({"model": {"id": "kimi-test", "providerID": "p"}})),
        (
            "user",
            json!({"text": "add a dark mode to the page", "files": [{"mime": "image/png", "data": "QUJD", "source": {"type": "inline"}}, {"mime": "text/plain", "data": "eA==", "name": "notes.txt"}]}),
        ),
        (
            "assistant",
            json!({"model": {"id": "kimi-test"}, "cost": 0.5, "tokens": {"input": 10, "output": 4, "reasoning": 2, "cache": {"read": 90, "write": 0}}, "content": [
            {"type": "reasoning", "text": "think"}, {"type": "text", "text": "Sure."},
            {"type": "tool", "id": "o1", "name": "edit", "state": {"status": "completed", "input": {"filePath": "page.css", "oldString": "a", "newString": "b"}, "content": [{"type": "text", "text": "edited"}]}},
            {"type": "tool", "id": "o2", "name": "bash", "state": {"status": "error", "input": {"command": "npm test"}, "error": {"type": "x", "message": "exit 1"}}}]}),
        ),
        ("shell", json!({"command": "ls", "output": {"output": "page.css"}})),
        ("something-new", json!({"x": 1})),
        (
            "assistant",
            json!({"model": {"id": "kimi-test"}, "content": [], "error": {"type": "provider", "message": "slow down", "status": 429}}),
        ),
    ]
}

/// F-0519, F-0669: recorded from OpenCode with a GPT model, which edits by patches. One that failed changed
/// nothing, and a file has one name, whichever tool it was that changed it.
#[test]
fn patches_of_opencode_count_as_edits() {
    let case = Case::new();
    let path = case.homes.opencode.clone().unwrap().join("opencode.db");
    let db = database(&path, true, &case.cwd());
    let add = |at: i64, id: &str, kind: &str, data: Value| {
        let insert = "INSERT INTO session_message VALUES (?1, 'ses_1', ?2, ?3, ?3, ?4)";
        db.execute(insert, rusqlite::params![id, kind, at, data.to_string()]).unwrap();
    };
    add(1, "msg_1", "user", json!({"text": "rename the greeting everywhere"}));
    add(2, "msg_2", "assistant", json!({"model": {"id": "gpt-test"}}));
    let good = "*** Begin Patch\n*** Update File: b.txt\n@@\n-one\n+two\n*** Update File: old.txt\n*** Move to: new.txt\n@@\n-one\n+two\n*** End Patch";
    let bad = "*** Begin Patch\n*** Update File: a.txt\n@@\n-helo\n+hello\n*** End Patch";
    let missed = "patch verification failed: Failed to find expected lines in a.txt:\nhelo";
    let whole = format!("{}/b.txt", case.cwd());
    let parts = [
        json!({"type": "tool", "id": "o1", "name": "patch", "state": {"status": "error", "input": {"patchText": bad}, "error": {"type": "tool.execution", "message": missed}}}),
        json!({"type": "tool", "id": "o2", "name": "patch", "state": {"status": "completed", "input": {"patchText": good}, "content": [{"type": "text", "text": "Applied"}], "metadata": {"files": [{"file": "b.txt"}, {"file": "new.txt"}]}}}),
        json!({"type": "tool", "id": "o3", "name": "edit", "state": {"status": "completed", "input": {"filePath": whole, "oldString": "two", "newString": "three"}, "content": [{"type": "text", "text": "edited"}]}}),
    ];
    for (at, data) in parts.iter().enumerate() {
        let insert = "INSERT INTO session_part VALUES ('msg_2', 'ses_1', ?1, 'tool', ?2)";
        db.execute(insert, rusqlite::params![at as i64, data.to_string()]).unwrap();
    }
    let session = case.only();
    let summary = case.homes.summary(&session).unwrap();
    assert_eq!(summary.edited, ["b.txt", "old.txt", "new.txt"].map(PathBuf::from));
    assert_eq!(summary.last_failure.as_deref(), Some("a.txt: these lines are not there: helo"));
    let (messages, report) = case.import(&session);
    assert_eq!(report.edited, summary.edited);
    let kept = json!({ "patchText": good }).to_string();
    assert!(messages.contains(&format!("Assistant: o2 apply_patch {kept}")), "{messages:?}");
}

/// OC-052, OC-121, CX-115: version 2, open in another program, left in the middle, and closed.
#[test]
fn an_opencode_database_is_read_and_never_touched() {
    let case = Case::new();
    let path = case.homes.opencode.clone().unwrap().join("opencode.db");
    let db = database(&path, true, &case.cwd());
    for (i, (kind, data)) in new_messages().iter().enumerate() {
        let insert = "INSERT INTO session_message VALUES (?1, 'ses_1', ?2, ?3, ?4, ?5)";
        db.execute(
            insert,
            rusqlite::params![
                format!("msg_{i}"),
                kind,
                i as i64,
                1_798_629_000_000_i64 + i as i64,
                data.to_string()
            ],
        )
        .unwrap();
    }
    let want = [
        "User: add a dark mode to the page",
        "User: image/png QUJD",
        "User: [Attached: notes.txt]",
        "Assistant: (think)",
        "Assistant: Sure.",
        r#"Assistant: o1 Edit {"file_path":"page.css","old_string":"a","new_string":"b"}"#,
        r#"Assistant: o2 Bash {"command":"npm test"}"#,
        "Tool: o1 edited",
        "Tool: o2 failed: exit 1",
    ];
    // Its program has it open, and most of it is still in the log beside the file.
    let session = case.only();
    assert_eq!((session.title.as_str(), session.used_at), ("Dark mode", 1_798_630_000_000));
    let (messages, report) = case.import(&session);
    assert_eq!(messages, want);
    assert_eq!((report.unknown, report.edited), (1, vec!["page.css".into()]));
    let summary = case.homes.summary(&session).unwrap();
    assert_eq!(
        (summary.stopped, summary.last_failure.as_deref()),
        (Stopped::UsageLimit, Some("npm test: exit 1"))
    );

    // The program was killed: the log is there, and nobody shares memory.
    let killed = case.place.dir.path().join("killed");
    fs::create_dir(&killed).unwrap();
    for ending in ["", "-wal"] {
        fs::copy(
            path.with_file_name(format!("opencode.db{ending}")),
            killed.join(format!("opencode.db{ending}")),
        )
        .unwrap();
    }
    // The copy that this takes is made where we say, and is gone afterwards.
    let scratch = case.place.dir.path().join("scratch");
    let homes = Homes { opencode: Some(killed.clone()), scratch: Some(scratch.clone()), ..Homes::default() };
    let before = picture(&killed);
    let found = homes.sessions(None, 5);
    assert_eq!(homes.summary(&found[0]).unwrap().prompts.len(), 1);
    assert!(picture(&killed) == before);
    assert_eq!(fs::read_dir(&scratch).unwrap().count(), 0);
    fs::remove_dir(&scratch).unwrap();
    fs::write(&scratch, "in the way").unwrap();
    assert!(homes.summary(&found[0]).is_err(), "it was copied somewhere else");

    // Undone messages are not part of it, and closed it is one file.
    db.execute(
        "UPDATE session_v2 SET revert = ?1, time_updated = time_updated + 1",
        [json!({"messageID": "msg_2"}).to_string()],
    )
    .unwrap();
    drop(db);
    let session = case.only();
    assert_eq!(case.import(&session).0, want[..3]);
}

fn old_parts() -> Vec<(Value, Vec<Value>)> {
    let tool = json!({"type": "tool", "callID": "o1", "tool": "write", "state": {"status": "completed", "input": {"filePath": "a.txt", "content": "x"}, "output": "written", "title": "a.txt", "metadata": {}, "time": {"start": 1, "end": 2}}});
    vec![
        (
            json!({"id": "msg_a", "role": "user", "time": {"created": 1_798_629_000_000_u64}}),
            vec![json!({"type": "text", "text": "write a file for me"})],
        ),
        (
            json!({"id": "msg_b", "role": "assistant", "modelID": "glm-test", "cost": 0.1, "tokens": {"input": 1, "output": 1, "reasoning": 0, "cache": {"read": 0, "write": 0}}, "time": {"created": 1_798_629_001_000_u64},
                "error": {"name": "MessageAbortedError", "data": {"message": "aborted"}}}),
            vec![
                json!({"type": "step-start"}),
                json!({"type": "text", "text": "Here."}),
                tool,
                json!({"type": "step-finish"}),
            ],
        ),
    ]
}

#[test]
fn older_opencode_sessions_are_read_as_well() {
    let want = [
        "User: write a file for me",
        "Assistant: Here.",
        r#"Assistant: o1 Write {"file_path":"a.txt","content":"x"}"#,
        "Tool: o1 written",
    ];
    let check = |case: &Case| {
        let session = case.only();
        let summary = case.homes.summary(&session).unwrap();
        assert_eq!((summary.stopped, summary.model.as_deref()), (Stopped::Interrupted, Some("glm-test")));
        assert_eq!(case.import(&session).0, want);
    };
    // Version 1 of the database.
    let case = Case::new();
    let db = database(&case.homes.opencode.clone().unwrap().join("opencode.db"), false, &case.cwd());
    for (message, parts) in old_parts() {
        let id = message["id"].as_str().unwrap();
        db.execute(
            "INSERT INTO message VALUES (?1, 'ses_1', ?2, ?3)",
            rusqlite::params![id, message["time"]["created"].as_i64(), message.to_string()],
        )
        .unwrap();
        for (i, part) in parts.iter().enumerate() {
            db.execute(
                "INSERT INTO part VALUES (?1, ?2, 'ses_1', ?3)",
                rusqlite::params![format!("prt_{id}_{i}"), id, part.to_string()],
            )
            .unwrap();
        }
    }
    check(&case);
    drop(db);

    // And one file for each piece, before there was a database.
    let case = Case::new();
    let storage = case.homes.opencode.clone().unwrap().join("storage");
    write(
        &storage.join("session/p/ses_1.json"),
        &[json!({"id": "ses_1", "directory": case.cwd(), "title": "t", "time": {"updated": 5}})],
    );
    for (message, parts) in old_parts() {
        let id = message["id"].as_str().unwrap();
        write(&storage.join(format!("message/ses_1/{id}.json")), std::slice::from_ref(&message));
        for (i, part) in parts.iter().enumerate() {
            write(&storage.join(format!("part/{id}/prt_{i}.json")), std::slice::from_ref(part));
        }
    }
    check(&case);
}

/// STATE-024, STATE-184: whatever is in these files, it is a bad session and never a crash.
#[test]
fn damaged_files_of_other_agents_hide_nothing_and_break_nothing() {
    let case = Case::new();
    let home = case.homes.codex.clone().unwrap();
    let path = home.join("sessions/2026/12/30/rollout-1-x-1.jsonl");
    write(&path, &codex_lines(&case.cwd()));
    let good = fs::read(&path).unwrap();
    let mut state = 77u64;
    for round in 0..300 {
        let mut bad = good.clone();
        for _ in 0..1 + round % 20 {
            state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            let at = (state >> 20) as usize % bad.len();
            match state >> 60 {
                0..8 => bad[at] = (state >> 8) as u8,
                8..12 => bad.truncate(at.max(1)),
                _ => drop(bad.splice(at..at, b"-1e999\n{[".iter().copied())),
            }
        }
        let other = path.with_file_name("rollout-2-bad.jsonl");
        fs::write(&other, &bad).unwrap();
        let all = case.homes.sessions(None, 10);
        assert!(all.iter().any(|s| s.path == path), "round {round}");
        for session in all.iter().filter(|s| s.path == other) {
            let _ = case.homes.summary(session);
            let _ = case.place.store.import(session, new_in(&case.place.project), &|text| text.to_owned());
        }
    }
    for home in [&case.homes.claude_code, &case.homes.opencode].into_iter().flatten() {
        fs::create_dir_all(home.join("projects/x")).unwrap();
        fs::write(home.join("projects/x/a.jsonl"), &good[..500]).unwrap();
        fs::write(home.join("opencode.db"), b"SQLite format 3\0 and then nothing of the kind").unwrap();
    }
}
