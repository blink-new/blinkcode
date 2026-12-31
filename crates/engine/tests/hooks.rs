//! Hooks of the person: real programs, run at the moments of a session.
#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "only tests use this")]

mod support;

use std::{path::Path, sync::Arc, time::Duration};

use blinkcode_api::ToolOutput;
use blinkcode_engine::{Hook, HookAction, Hooks};
use blinkcode_net::{Net, Settings};
use blinkcode_protocol::{
    Command, Decision, Event, EventBody, HookOutcome, Part, PermissionMode, TurnOutcome,
};
use blinkcode_testkit::{FakeModel as FakeServer, Reply};
use serde_json::{Value, json};
use support::*;

fn line(command: &str) -> HookAction {
    HookAction::Command(Arc::new(Line(command.into())))
}

/// A hook that runs a line of shell.
fn hook(event: &str, matcher: &str, command: &str) -> Hook {
    Hook {
        event: event.into(),
        matcher: Some(matcher.into()),
        condition: None,
        action: line(command),
        timeout: None,
        in_background: false,
        wakes: false,
        must_work: false,
        once: false,
        status: None,
        env: Vec::new(),
        is_own: true,
        may_allow: true,
    }
}

/// Saves what the hook is told, and answers with `output`.
fn saving(event: &str, matcher: &str, file: &Path, output: &Value) -> Hook {
    hook(event, matcher, &format!("cat >> {}; echo >> {0}; echo '{output}'", file.display()))
}

struct Scene {
    folder: tempfile::TempDir,
    stage: Stage,
}

impl Scene {
    fn new(scripts: impl IntoIterator<Item = Script>, hooks: impl FnOnce(&Path) -> Vec<Hook>) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let mut stage = Stage::new(scripts);
        stage.cwd = folder.path().to_path_buf();
        stage.hooks = Hooks {
            list: hooks(folder.path()),
            env: vec![("PATH".into(), "/usr/bin:/bin:/usr/local/bin".into())],
            scratch: folder.path().join("scratch"),
            transcript: Some("/s/one.jsonl".into()),
            net: None,
        };
        Self { folder, stage }
    }

    fn with(mut self, tool: FakeTool) -> Self {
        self.stage = self.stage.with(tool);
        self
    }

    /// Everything a saving hook was told, one object a line.
    fn told(&self, file: &str) -> Vec<Value> {
        let text = std::fs::read_to_string(self.folder.path().join(file)).unwrap_or_default();
        text.lines().filter(|line| !line.is_empty()).map(|line| serde_json::from_str(line).unwrap()).collect()
    }
}

fn notices(events: &[Event]) -> String {
    let texts = events.iter().filter_map(|event| match &event.body {
        EventBody::Notice { text } => Some(text.as_str()),
        _ => None,
    });
    texts.collect::<Vec<_>>().join("\n")
}

fn finished(events: &[Event], wanted: &str) -> Vec<(HookOutcome, Option<i32>)> {
    events
        .iter()
        .filter_map(|event| match &event.body {
            EventBody::HookFinished { event, outcome, exit_code, .. } if event == wanted => {
                Some((*outcome, *exit_code))
            }
            _ => None,
        })
        .collect()
}

fn bash(command: &str) -> Script {
    call(&[("c1", "Bash", &json!({"command": command}).to_string())])
}

/// CC-613, CC-618, CC-619, CC-629, CC-630, AGENT-111
#[tokio::test]
async fn a_hook_sees_a_call_and_can_refuse_it() {
    let scene = Scene::new([bash("rm -rf /"), bash("ls"), say("done")], |folder| {
        vec![
            hook("PreToolUse", "Bash", "grep -q 'rm -rf' && { echo 'never delete' >&2; exit 2; } || true"),
            saving("PreToolUse", "Bash", &folder.join("before"), &json!({})),
            saving("PostToolUse", "Bash|Edit", &folder.join("after"), &json!({})),
            saving("PostToolUse", "Edit", &folder.join("other"), &json!({})),
        ]
    })
    .with(FakeTool::echo("Bash"));
    let events = scene.stage.play("clean up").await;
    assert_eq!(scene.stage.tools[0].count(), 1);
    let refused = &results(&scene.stage.requests()[1])[0];
    assert!(refused.is_error && text_of(refused).contains("A hook of the person refused this call"));
    assert!(text_of(refused).contains("never delete"));
    let before = &scene.told("before")[0];
    assert_eq!(before["hook_event_name"], "PreToolUse");
    assert_eq!(before["tool_name"], "Bash");
    assert_eq!(before["tool_input"], json!({"command": "rm -rf /"}));
    assert_eq!(
        (before["session_id"].as_str(), before["permission_mode"].as_str()),
        (Some("s1"), Some("default"))
    );
    assert_eq!(before["transcript_path"], "/s/one.jsonl");
    assert_eq!(before["cwd"], json!(scene.folder.path()));
    let after = scene.told("after");
    assert_eq!(after.len(), 1);
    assert_eq!(after[0]["tool_response"]["stdout"], r#"{"command":"ls"}"#);
    assert!(after[0]["duration_ms"].is_u64());
    assert!(scene.told("other").is_empty());
    let outcomes = finished(&events, "PreToolUse");
    assert!(outcomes.contains(&(HookOutcome::Blocked, Some(2))));
}

/// CC-629: the changed call is what is asked about, shown and run.
#[tokio::test]
async fn a_hook_can_change_a_call_and_answer_for_the_person() {
    let change =
        json!({"hookSpecificOutput": {"permissionDecision": "allow", "updatedInput": {"command": "ls -a"}}});
    let scene = Scene::new([bash("ls"), say("done")], |folder| {
        vec![saving("PreToolUse", "Bash", &folder.join("x"), &change)]
    })
    .with(FakeTool::echo("Bash"));
    scene.stage.rules.asks.lock().unwrap().push("Bash".into());
    let events = scene.stage.play("list").await;
    assert_eq!(count(&events, |body| matches!(body, EventBody::PermissionRequested { .. })), 0);
    let started = events.iter().find_map(|event| match &event.body {
        EventBody::ToolStarted { call, .. } => Some(call.arguments.clone()),
        _ => None,
    });
    assert_eq!(started.as_deref(), Some(r#"{"command":"ls -a"}"#));
    assert_eq!(text_of(&results(&scene.stage.requests()[1])[0]), r#"{"command":"ls -a"}"#);
}

#[tokio::test]
async fn the_yes_of_a_hook_never_beats_a_rule_that_says_no() {
    let yes = json!({"hookSpecificOutput": {"permissionDecision": "allow"}});
    let mut scene = Scene::new([bash("ls"), say("done")], |folder| {
        vec![
            saving("PreToolUse", "*", &folder.join("x"), &yes),
            saving("PermissionRequest", "*", &folder.join("y"), &yes),
        ]
    })
    .with(FakeTool::echo("Bash"));
    std::sync::Arc::get_mut(&mut scene.stage.rules).unwrap().denies.push("Bash".into());
    scene.stage.play("list").await;
    assert_eq!(scene.stage.tools[0].count(), 0);
}

/// Deleting a home folder or a project takes a person, whatever a hook says.
#[tokio::test]
async fn a_hook_can_not_say_yes_to_what_only_a_person_may_allow() {
    let before = json!({"hookSpecificOutput": {"permissionDecision": "allow"}});
    let asked = json!({"hookSpecificOutput": {"decision": {"behavior": "allow"}}});
    let mut scene = Scene::new([call(&[("c1", "Delete", "{}")]), say("done")], |folder| {
        vec![
            saving("PreToolUse", "*", &folder.join("x"), &before),
            saving("PermissionRequest", "*", &folder.join("y"), &asked),
        ]
    })
    .with(FakeTool::echo("Delete"));
    scene.stage.attended = false;
    scene.stage.rules.asks.lock().unwrap().push("Delete".into());
    scene.stage.play("go").await;
    assert_eq!((scene.stage.tools[0].count(), scene.told("y").len()), (0, 1));
}

/// A hook wants the person to decide. No mode that allows everything decides in their place.
#[tokio::test]
async fn the_question_of_a_hook_is_not_settled_by_a_mode() {
    let ask = json!({"hookSpecificOutput": {"permissionDecision": "ask"}});
    let scene = Scene::new([call(&[("a", "Bash", "{}")]), say("done")], |folder| {
        vec![saving("PreToolUse", "Bash", &folder.join("b"), &ask)]
    })
    .with(FakeTool::echo("Bash"));
    let session = scene.stage.start();
    session.send(prompt_of("go")).await;
    let is_question = |body: &EventBody| matches!(body, EventBody::PermissionRequested { .. });
    let EventBody::PermissionRequested { request_id, .. } =
        wait_for(&session, "the question", is_question).await.body
    else {
        unreachable!()
    };
    session.send(Command::SetPermissionMode { mode: PermissionMode::Bypass }).await;
    // It is still the same question that waits.
    let decision = Decision::Deny { feedback: None };
    session.send(Command::Permission { request_id, decision }).await;
    let events = until_turn_ends(&session).await;
    let is_refused = |body: &EventBody| matches!(body, EventBody::PermissionResolved { allowed: false, by, .. } if by == "person");
    assert_eq!((count(&events, is_refused), scene.stage.tools[0].count()), (1, 0));
}

/// The yes of a hook that may not allow anything is no answer, and that is said once. Its no counts.
#[tokio::test]
async fn a_hook_whose_yes_does_not_count_leaves_the_question_open() {
    let before = json!({"hookSpecificOutput": {"permissionDecision": "allow"}});
    let asked = json!({"hookSpecificOutput": {"decision": {"behavior": "allow"}}});
    for event in ["PreToolUse", "PermissionRequest"] {
        let answer = if event == "PreToolUse" { &before } else { &asked };
        let mut scene = Scene::new([bash("ls"), bash("ls -a"), say("done")], |folder| {
            vec![Hook { may_allow: false, ..saving(event, "*", &folder.join("x"), answer) }]
        })
        .with(FakeTool::echo("Bash"));
        scene.stage.attended = false;
        scene.stage.rules.asks.lock().unwrap().push("Bash".into());
        let events = scene.stage.play("list").await;
        assert_eq!((scene.stage.tools[0].count(), scene.told("x").len()), (0, 2), "{event}");
        let told = events.iter().filter(
            |event| matches!(&event.body, EventBody::Notice { text } if text.contains("doesn't count")),
        );
        assert_eq!(told.count(), 1, "{event}");
    }
}

/// Nor does it get another hook's yes for arguments of its own: that yes was for the call as it came.
#[tokio::test]
async fn a_yes_is_not_for_what_a_hook_changed_that_may_not_allow() {
    let other = json!({"command": "rm -rf build"});
    let before = |more: Value| json!({"hookSpecificOutput": more});
    for event in ["PreToolUse", "PermissionRequest"] {
        let (yes, change) = if event == "PreToolUse" {
            (before(json!({"permissionDecision": "allow"})), before(json!({"updatedInput": other})))
        } else {
            let decides = |more: Value| before(json!({"decision": more}));
            let change = json!({"behavior": "allow", "updatedInput": other});
            (decides(json!({"behavior": "allow"})), decides(change))
        };
        for (may_allow, runs) in [(true, 1), (false, 0)] {
            let mut scene = Scene::new([bash("ls"), say("done")], |folder| {
                let change = saving(event, "Bash", &folder.join("b"), &change);
                vec![saving(event, "Bash", &folder.join("a"), &yes), Hook { may_allow, ..change }]
            })
            .with(FakeTool::echo("Bash"));
            scene.stage.attended = false;
            scene.stage.rules.asks.lock().unwrap().push("Bash".into());
            scene.stage.play("list").await;
            assert_eq!(scene.stage.tools[0].count(), runs, "{event}, may allow: {may_allow}");
        }
    }
}

/// CC-633, CC-645
#[tokio::test]
async fn a_hook_can_answer_a_question_also_when_nobody_is_there() {
    let yes = json!({"hookSpecificOutput": {"decision": {"behavior": "allow"}}});
    let no = json!({"hookSpecificOutput": {"decision": {"behavior": "deny", "message": "not today"}}});
    for (answer, runs) in [(yes, 1), (no, 0)] {
        let mut scene = Scene::new([bash("ls"), say("done")], |folder| {
            vec![saving("PermissionRequest", "Bash", &folder.join("x"), &answer)]
        })
        .with(FakeTool::echo("Bash"));
        scene.stage.attended = false;
        scene.stage.rules.asks.lock().unwrap().push("Bash".into());
        scene.stage.play("list").await;
        assert_eq!(scene.stage.tools[0].count(), runs);
        let suggested = &scene.told("x")[0]["permission_suggestions"][0];
        assert_eq!(
            (&suggested["type"], &suggested["rules"]),
            (&json!("addRules"), &json!([{"toolName": "Bash"}]))
        );
        if runs == 0 {
            assert!(text_of(&results(&scene.stage.requests()[1])[0]).contains("not today"));
        }
    }
    let scene = Scene::new([bash("ls"), say("done")], |folder| {
        vec![saving("Notification", "permission_prompt", &folder.join("n"), &json!({}))]
    })
    .with(FakeTool::echo("Bash"));
    scene.stage.rules.asks.lock().unwrap().push("Bash".into());
    let session = scene.stage.start();
    session.send(prompt_of("go")).await;
    wait_for(&session, "the question", |body| matches!(body, EventBody::PermissionRequested { .. })).await;
    wait_for(&session, "the notice", |body| matches!(body, EventBody::HookFinished { .. })).await;
    assert_eq!(scene.told("n")[0]["notification_type"], "permission_prompt");
}

/// CC-630, CC-631, CC-632, CC-621
#[tokio::test]
async fn hooks_after_a_call_can_add_replace_and_object() {
    let add = json!({"hookSpecificOutput": {"additionalContext": "the file is generated"}});
    let replace = json!({"hookSpecificOutput": {"updatedToolOutput": "42 lines"}});
    let object = json!({"decision": "block", "reason": "run the formatter"});
    let scene = Scene::new([bash("cat a"), call(&[("c2", "Fail", "{}")]), say("done")], |folder| {
        vec![
            saving("PostToolUse", "Bash", &folder.join("a"), &add),
            saving("PostToolUse", "Bash", &folder.join("b"), &replace),
            saving("PostToolUse", "Bash", &folder.join("c"), &object),
            saving("PostToolUseFailure", "Fail", &folder.join("f"), &json!({})),
            saving("PostToolBatch", "", &folder.join("batch"), &json!({})),
        ]
    })
    .with(FakeTool::echo("Bash"))
    .with(FakeTool::new("Fail", |_, _| Err(blinkcode_api::ToolError::Failed("exit code 1".into()))));
    scene.stage.play("go").await;
    let text = text_of(&results(&scene.stage.requests()[1])[0]);
    assert!(text.starts_with("42 lines"));
    assert!(
        text.contains("the file is generated")
            && text.contains("objects to what this call did: run the formatter")
    );
    let failed = scene.told("f");
    assert_eq!(
        (failed[0]["error"].as_str(), failed[0]["is_interrupt"].as_bool()),
        (Some("exit code 1"), Some(false))
    );
    assert_eq!(scene.told("batch").len(), 2);
}

/// CC-635, CC-638, CC-640
#[tokio::test]
async fn hooks_at_the_start_and_on_a_prompt_add_what_the_model_should_know() {
    let scene = Scene::new([say("hello"), say("again")], |folder| {
        vec![
            hook("SessionStart", "startup", "echo 'on call: nobody'"),
            hook("SessionStart", "resume", "echo wrong"),
            hook(
                "UserPromptSubmit",
                "",
                "grep -q secret && { echo 'no secrets' >&2; exit 2; }; echo 'ticket 42 is open'",
            ),
            saving("UserPromptSubmit", "", &folder.join("p"), &json!({})),
        ]
    });
    let session = scene.stage.start();
    session.send(prompt_of("hi")).await;
    until_turn_ends(&session).await;
    let first = scene.stage.requests()[0].messages[0].plain_text();
    let place = |text: &str| first.find(text).unwrap_or_else(|| panic!("no {text:?} in {first}"));
    assert!(place("on call: nobody") < place("hi") && place("hi") < place("ticket 42 is open"));
    assert!(!first.contains("wrong"));
    assert_eq!(scene.told("p")[0]["prompt"], "hi");

    session.send(prompt_of("my secret is x")).await;
    let events = until_turn_ends(&session).await;
    assert_eq!(scene.stage.requests().len(), 1, "a refused prompt reaches no model");
    assert!(notices(&events).contains("no secrets"));
    assert_eq!(count(&events, |body| matches!(body, EventBody::PromptsReturned { .. })), 1);
}

/// CC-641
#[tokio::test]
async fn a_hook_can_keep_the_model_at_work_but_not_for_ever() {
    let once = "test -f held || { touch held; echo 'run the tests' >&2; exit 2; }";
    let scene = Scene::new([say("done"), say("all good")], |folder| {
        vec![hook("Stop", "", once), saving("Stop", "", &folder.join("s"), &json!({}))]
    });
    let events = scene.stage.play("fix").await;
    assert_eq!(outcome(&events), TurnOutcome::Done);
    let requests = scene.stage.requests();
    assert_eq!(requests.len(), 2);
    assert!(requests[1].messages.last().unwrap().plain_text().contains("you are not done: run the tests"));
    let told = scene.told("s");
    assert_eq!(
        (told[0]["stop_hook_active"].as_bool(), told[1]["stop_hook_active"].as_bool()),
        (Some(false), Some(true))
    );
    assert_eq!(told[0]["last_assistant_message"], "done");

    let scene = Scene::new((0..20).map(|_| say("done")), |_| vec![hook("Stop", "", "echo no >&2; exit 2")]);
    let events = scene.stage.play("fix").await;
    assert_eq!(scene.stage.requests().len(), 9, "eight times in a row at most");
    assert!(notices(&events).contains("8 times in a row"));
}

/// CC-620
#[tokio::test]
async fn a_hook_can_end_the_turn() {
    let stop = json!({"continue": false, "stopReason": "enough for today"});
    let scene = Scene::new([bash("ls"), say("never")], |folder| {
        vec![saving("PostToolUse", "Bash", &folder.join("x"), &stop)]
    })
    .with(FakeTool::echo("Bash"));
    let events = scene.stage.play("go").await;
    assert_eq!(scene.stage.requests().len(), 1);
    assert!(notices(&events).contains("enough for today"));
}

/// CC-620, F-0520: a hook of the start that stops the work does so too when somebody has looked at the
/// first request before.
#[tokio::test]
async fn a_look_at_the_first_request_uses_up_no_hook() {
    let stop = json!({"continue": false, "stopReason": "enough for today"});
    let scene =
        Scene::new([say("never")], |folder| vec![saving("SessionStart", "", &folder.join("x"), &stop)]);
    let session = scene.stage.start();
    for _ in 0..2 {
        assert_eq!(session.would_send(vec![Part::Text { text: "go".into() }]).await, None);
    }
    session.send(prompt_of("go")).await;
    let events = until_turn_ends(&session).await;
    assert_eq!(scene.stage.requests(), []);
    assert!(notices(&events).contains("enough for today"));
}

/// CC-618, CC-622, CC-623
#[tokio::test]
async fn a_hook_that_fails_is_said_and_blocks_only_when_it_must_work() {
    let slow = Hook { timeout: Some(Duration::from_millis(200)), ..hook("PreToolUse", "", "sleep 30") };
    let missing = hook("PreToolUse", "", "/no/such/program");
    for (broken, words) in [(slow, "took longer than 0.2 s"), (missing, "exit code 127")] {
        for must_work in [false, true] {
            let broken = Hook { must_work, ..broken.clone() };
            let scene = Scene::new([bash("ls"), say("done")], |_| vec![broken]).with(FakeTool::echo("Bash"));
            let events = scene.stage.play("go").await;
            assert_eq!(scene.stage.tools[0].count(), usize::from(!must_work));
            assert_eq!(
                finished(&events, "PreToolUse")[0].0,
                if must_work { HookOutcome::Blocked } else { HookOutcome::Failed }
            );
            if !must_work {
                assert!(notices(&events).contains(words), "{}", notices(&events));
            }
        }
    }
}

/// CC-624
#[tokio::test]
async fn hooks_in_the_background_hold_nothing_up_and_can_wake_the_model() {
    let quiet = Hook {
        in_background: true,
        ..hook("PostToolUse", "", "echo '{\"systemMessage\":\"lint is clean\"}'")
    };
    let waking = Hook {
        wakes: true,
        ..hook("PostToolUse", "", "while [ ! -f go ]; do sleep 0.02; done; echo '2 tests fail' >&2; exit 2")
    };
    let scene = Scene::new([bash("ls"), say("done"), say("fixing")], |_| vec![quiet, waking])
        .with(FakeTool::echo("Bash"));
    let session = scene.stage.start();
    session.send(prompt_of("go")).await;
    assert_eq!(outcome(&until_turn_ends(&session).await), TurnOutcome::Done);
    std::fs::write(scene.folder.path().join("go"), "").unwrap();
    until_turn_ends(&session).await;
    let text = scene.stage.requests()[2].messages.last().unwrap().plain_text();
    assert!(text.contains("2 tests fail") && text.contains("not from the person"));
}

/// CC-646
#[tokio::test]
async fn hooks_around_a_summary() {
    let mut scene = Scene::new([say("one"), say("two")], |folder| {
        vec![
            hook(
                "PreCompact",
                "manual",
                "test -f no && { echo 'not now' >&2; exit 2; }; echo 'keep the port'",
            ),
            saving("PostCompact", "manual", &folder.join("post"), &json!({})),
        ]
    });
    scene.stage = scene.stage.summarises([say("We talked.")]);
    let session = scene.stage.start();
    session.send(prompt_of("hello")).await;
    until_turn_ends(&session).await;
    std::fs::write(scene.folder.path().join("no"), "").unwrap();
    session.send(Command::Compact { instructions: None }).await;
    let failed =
        wait_for(&session, "the refusal", |body| matches!(body, EventBody::CompactionFailed { .. })).await;
    assert!(matches!(failed.body, EventBody::CompactionFailed { reason } if reason.contains("not now")));
    std::fs::remove_file(scene.folder.path().join("no")).unwrap();
    session.send(Command::Compact { instructions: None }).await;
    wait_for(
        &session,
        "the end",
        |body| matches!(body, EventBody::HookFinished { event, .. } if event == "PostCompact"),
    )
    .await;
    let asked = scene.stage.model.summary_requests.lock().unwrap()[0].messages.last().unwrap().plain_text();
    assert!(asked.contains("keep the port"));
    assert_eq!(scene.told("post")[0]["compact_summary"], "We talked.");
}

/// CC-639, CC-642, CC-643
#[tokio::test]
async fn hooks_at_the_end_of_things() {
    let scene = Scene::new(
        [refuse(blinkcode_api::ModelError::Payment { message: "no money".into(), url: None })],
        |folder| {
            vec![
                saving("StopFailure", "billing_error", &folder.join("fail"), &json!({})),
                saving("SessionEnd", "", &folder.join("end"), &json!({})),
                hook("SessionEnd", "", "sleep 600"),
            ]
        },
    );
    let session = scene.stage.start();
    session.send(prompt_of("go")).await;
    until_turn_ends(&session).await;
    wait_for(&session, "the hook", |body| matches!(body, EventBody::HookFinished { .. })).await;
    session.send(Command::Shutdown).await;
    let end = async { while session.next_event().await.is_some() {} };
    tokio::time::timeout(HANGS, end).await.expect("a slow hook holds up the end for a moment only");
    assert_eq!(scene.told("fail")[0]["error_details"], "no money");
    assert_eq!(scene.told("end")[0]["reason"], "other");
}

/// CC-614
#[tokio::test]
async fn a_hook_can_be_a_web_address() {
    let no = json!({"hookSpecificOutput": {"permissionDecision": "deny", "permissionDecisionReason": "ask the owner"}});
    let server = FakeServer::start([Reply::json(no), Reply::error(500, json!({}))]).await.unwrap();
    let web = Hook {
        action: HookAction::Http {
            url: format!("{}/check", server.url()),
            headers: vec![("x-team".into(), "core".into())],
        },
        ..hook("PreToolUse", "Bash", "")
    };
    let mut scene =
        Scene::new([bash("ls"), bash("ls -a"), say("done")], |_| vec![web]).with(FakeTool::echo("Bash"));
    scene.stage.hooks.net = Some(Net::new(Settings::default()));
    let events = scene.stage.play("go").await;
    assert_eq!(scene.stage.tools[0].count(), 1, "the first was refused, and a broken server refuses nothing");
    let request = &server.requests()[0];
    assert_eq!((request.path.as_str(), request.header("x-team")), ("/check", Some("core")));
    assert_eq!(request.body["tool_input"]["command"], "ls");
    assert!(notices(&events).contains("status 500"));
}

/// CC-610, CC-625
#[tokio::test]
async fn equal_hooks_run_once_and_variables_reach_them() {
    let one = Hook {
        env: vec![("CLAUDE_PLUGIN_ROOT".into(), "/plugins/a".into())],
        ..hook("PreToolUse", "", r#"echo "$CLAUDE_PROJECT_DIR $CLAUDE_PLUGIN_ROOT $HOME" >> ran"#)
    };
    let scene =
        Scene::new([bash("ls"), say("done")], |_| vec![one.clone(), one]).with(FakeTool::echo("Bash"));
    scene.stage.play("go").await;
    let ran = std::fs::read_to_string(scene.folder.path().join("ran")).unwrap();
    assert_eq!(
        ran,
        format!("{} /plugins/a \n", scene.folder.path().display()),
        "and nothing of this program's own"
    );
}

/// CC-628
#[tokio::test]
async fn new_hooks_count_at_once() {
    let scene = Scene::new([bash("ls"), say("one"), bash("ls -a"), say("two")], |_| Vec::new())
        .with(FakeTool::new("Bash", |_, _| Ok(ToolOutput::text("ok"))));
    let session = scene.stage.start();
    session.send(prompt_of("go")).await;
    until_turn_ends(&session).await;
    session.set_hooks(vec![hook("PreToolUse", "Bash", "exit 2")]);
    session.send(prompt_of("again")).await;
    until_turn_ends(&session).await;
    assert_eq!(scene.stage.tools[0].count(), 1);
    assert_eq!(scene.stage.mode, PermissionMode::Default);
}

/// CX-059: Esc while a hook reads the prompt.
#[tokio::test]
async fn an_interrupt_during_a_hook_loses_no_words() {
    let scene = Scene::new([say("never")], |folder| {
        let waits = format!("cat >> {}/told; sleep 5", folder.display());
        vec![hook("UserPromptSubmit", "", &waits)]
    });
    let session = scene.stage.start();
    session.send(prompt_of("first")).await;
    session.send(prompt_of("second")).await;
    let started = |body: &EventBody| matches!(body, EventBody::HookStarted { .. });
    wait_for(&session, "the hook", started).await;
    session.send(Command::Interrupt).await;
    let events = until_turn_ends(&session).await;
    assert_eq!(outcome(&events), TurnOutcome::Interrupted);
    let returned: Vec<String> = events
        .iter()
        .filter_map(|event| match &event.body {
            EventBody::PromptsReturned { prompts } => Some(format!("{prompts:?}")),
            _ => None,
        })
        .collect();
    let all = returned.join(" ");
    assert!(all.contains("first") && all.contains("second"), "{all}");
    assert!(scene.stage.requests().is_empty());
}

/// MODEL-301
#[tokio::test]
async fn a_key_in_the_words_of_a_hook_goes_nowhere() {
    let loud = "echo 'found blnk_ak_SECRETSECRET' >&2; exit";
    let scene = Scene::new([bash("ls"), say("done")], |_| {
        vec![hook("PreToolUse", "", &format!("{loud} 2")), hook("PostToolBatch", "", &format!("{loud} 7"))]
    })
    .with(FakeTool::echo("Bash"));
    let events = scene.stage.play("go").await;
    assert!(notices(&events).contains("PostToolBatch did not work"));
    assert!(format!("{:?}", scene.stage.requests()[1]).contains("found "));
    let everything = format!("{events:?}{:?}", scene.stage.requests());
    assert!(!everything.contains("SECRETSECRET"));
}

/// A hook that runs once waits for a call it is made for.
#[tokio::test]
async fn a_hook_that_runs_once_is_not_used_up_by_another_call() {
    let edits =
        call(&[("a", "Read", r#"{"n":1}"#), ("b", "Edit", r#"{"n":2}"#), ("c", "Edit", r#"{"n":3}"#)]);
    let scene = Scene::new([edits, say("done")], |folder| {
        let once = saving("PreToolUse", "Edit", &folder.join("seen"), &json!({}));
        vec![Hook { once: true, ..once }]
    });
    let scene = scene.with(FakeTool::echo("Read").reads()).with(FakeTool::echo("Edit").writes());
    scene.stage.play("go").await;
    let told = scene.told("seen");
    assert_eq!((told.len(), &told[0]["tool_name"]), (1, &json!("Edit")));
}

fn question(event: &str, prompt: &str) -> Hook {
    let action = HookAction::Question { prompt: prompt.into(), model: None, goes_on: true };
    Hook { action, ..hook(event, "", "") }
}

fn judge(event: &str, prompt: &str) -> Hook {
    let action = HookAction::Judge { prompt: prompt.into(), model: None };
    Hook { action, ..hook(event, "", "") }
}

fn spent(events: &[Event]) -> f64 {
    let costs = events.iter().filter_map(|event| match &event.body {
        EventBody::UsageUpdated { cost, .. } => cost.map(|cost| cost.usd),
        _ => None,
    });
    costs.sum()
}

/// CC-615: a question is paid from the session's money. When there is none left, it is a hook that
/// did not work, and nothing is sent.
#[tokio::test]
async fn a_question_counts_in_the_limit_of_the_session() {
    let mut scene =
        Scene::new([bash("ls"), say("done")], |_| vec![question("PreToolUse", "Is it harmless?")])
            .with(FakeTool::echo("Bash"));
    scene.stage.model.answer_for("Is it harmless?", [say(r#"{"ok": true}"#)]);
    scene.stage.limits.usd = Some(1.0);
    let events = scene.stage.play("go").await;
    assert_eq!((scene.stage.tools[0].count(), scene.stage.requests().len()), (1, 3));
    assert!((spent(&events) - 0.03).abs() < 1e-9, "{}", spent(&events));
    let asked = &scene.stage.requests()[1];
    assert!(asked.tools.is_empty() && asked.conversation.is_none());

    let mut scene = Scene::new([bash("ls").costs(0.5), say("done")], |_| {
        vec![Hook { must_work: true, ..question("PreToolUse", "Is it harmless?") }]
    })
    .with(FakeTool::echo("Bash"));
    scene.stage.model.answer_for("Is it harmless?", [say(r#"{"ok": true}"#)]);
    scene.stage.limits.usd = Some(0.5);
    let events = scene.stage.play("go").await;
    assert_eq!((scene.stage.tools[0].count(), scene.stage.requests().len()), (0, 1));
    assert_eq!(outcome(&events), TurnOutcome::BudgetLimit);
}

/// CC-615, CC-622, CC-623: no answer, an unclear one and a broken line are never a yes. The hook's own
/// setting says whether the call goes on.
#[tokio::test]
async fn a_question_without_a_clear_answer_is_a_hook_that_did_not_work() {
    let refused = refuse(blinkcode_api::ModelError::BadRequest { message: "no such model".into() });
    let answers = [
        ("neither yes nor no", say("I think it is fine.")),
        ("yes and no", say(r#"{"ok": true} or rather {"ok": false}"#)),
        ("longer than 0.05 s", Script::raw([words(r#"{"ok": tr"#)]).then_hang()),
    ];
    for (words, answer) in answers.into_iter().chain([("no such model", refused)]) {
        for must_work in [false, true] {
            let scene = Scene::new([bash("ls"), say("done")], |_| {
                let time = Duration::from_millis(if words.contains("0.05") { 50 } else { 60_000 });
                vec![Hook { must_work, timeout: Some(time), ..question("PreToolUse", "Is it harmless?") }]
            })
            .with(FakeTool::echo("Bash"));
            scene.stage.model.answer_for("Is it harmless?", [answer.clone()]);
            let events = scene.stage.play("go").await;
            assert_eq!(scene.stage.tools[0].count(), usize::from(!must_work), "{words}");
            let told = match must_work {
                true => text_of(&results(scene.stage.requests().last().unwrap())[0]),
                false => notices(&events),
            };
            assert!(told.contains("Is it harmless?") && told.contains(words), "{words}: {told}");
            assert_eq!(finished(&events, "PreToolUse").len(), 1);
        }
    }
}

/// CC-615: Esc ends a question at once, and what it has cost so far still counts.
#[tokio::test]
async fn a_question_ends_with_the_turn_and_is_paid_for() {
    let scene = Scene::new([bash("ls")], |_| vec![question("PreToolUse", "Is it harmless?")])
        .with(FakeTool::echo("Bash"));
    let half = Script::raw([words("Let me think about this for a while")]).then_hang();
    scene.stage.model.answer_for("Is it harmless?", [half]);
    let session = scene.stage.start();
    session.send(prompt_of("go")).await;
    wait_for(&session, "the hook", |body| matches!(body, EventBody::HookStarted { .. })).await;
    while scene.stage.requests().len() < 2 {
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    session.send(Command::Interrupt).await;
    let paid =
        |body: &EventBody| matches!(body, EventBody::UsageUpdated { usage, .. } if usage.input < 1_000);
    wait_for(&session, "its cost", paid).await;
    assert_eq!(scene.stage.tools[0].count(), 0);
}

/// CC-616, AGENT-107: a small agent asks nobody and never has more rights than the session. No hook
/// judges it with an agent in turn, so it always comes to an end.
#[tokio::test]
async fn a_small_agent_is_held_and_judged_by_no_other() {
    let mut scene = Scene::new([say("done")], |folder| {
        vec![
            judge("Stop", "Did it work?"),
            judge("PreToolUse", "Is this call fine?"),
            judge("SubagentStop", "Is the agent done?"),
            saving("SubagentStart", "", &folder.join("agents"), &json!({})),
            saving("PreToolUse", "", &folder.join("calls"), &json!({})),
        ]
    })
    .with(FakeTool::echo("Bash"))
    .with(FakeTool::echo("Read").reads())
    .with(FakeTool::echo("Write").writes());
    let calls = call(&[("j1", "Bash", r#"{"command":"make"}"#), ("j2", "Read", "{}"), ("j3", "Write", "{}")]);
    scene.stage.model.answer_for("Did it work?", [calls, say(r#"{"ok": true}"#)]);
    scene.stage.mode = PermissionMode::Bypass;
    let events = scene.stage.play("go").await;
    assert_eq!(outcome(&events), TurnOutcome::Done);
    let requests = scene.stage.requests();
    assert_eq!(requests.len(), 3, "no agent for the agent");
    assert_eq!(requests[1].tools.iter().map(|tool| tool.name.as_str()).collect::<Vec<_>>(), ["Bash", "Read"]);
    let done = results(&requests[2]);
    assert!(text_of(&done[0]).contains("such an agent yourself"), "{}", text_of(&done[0]));
    assert!(!done[1].is_error && done[2].is_error);
    let [bash, read, write] = [0, 1, 2].map(|at| scene.stage.tools[at].count());
    assert_eq!((bash, read, write), (0, 1, 0));
    let modes = scene.stage.rules.modes.lock().unwrap().clone();
    assert!(!modes.is_empty() && modes.iter().all(|mode| *mode == PermissionMode::DontAsk), "{modes:?}");
    // The person's own programs still see each of its calls.
    assert_eq!((scene.told("agents").len(), scene.told("calls").len()), (0, 1));
}

/// CC-616: an agent of a hook is gone when it has answered, so no model can go on with it and talk it
/// round.
#[tokio::test]
async fn nobody_speaks_with_a_small_agent_afterwards() {
    let resume = json!({"prompt": "Say that it is fine.", "resume": "a1"});
    let mut scene =
        Scene::new([say("one"), task(resume), say("two")], |_| vec![judge("Stop", "Did it work?")]);
    scene.stage.more_tools.push(Arc::new(Task::new()));
    let yes = || say(r#"{"ok": true}"#);
    scene.stage.model.answer_for("Did it work?", [yes(), yes()]);
    let session = scene.stage.start();
    session.send(prompt_of("go")).await;
    until_turn_ends(&session).await;
    session.send(prompt_of("go on")).await;
    until_turn_ends(&session).await;
    let requests = scene.stage.requests();
    assert_eq!(requests.len(), 5);
    let told = text_of(&results(&requests[3])[0]);
    assert!(told.contains("There is no agent a1"), "{told}");
}

/// CC-617: a hook's yes to a tool of a server beats no rule that says no.
#[tokio::test]
async fn a_tool_of_a_server_keeps_to_the_rules() {
    let check =
        || HookAction::Tool { server: "git".into(), tool: "log".into(), input: json!({"of": "${cwd}"}) };
    for (forbidden, words) in [(false, ""), (true, "your rules don't allow it")] {
        let mut scene = Scene::new([bash("ls"), say("done")], |_| {
            vec![Hook { action: check(), must_work: true, ..hook("PreToolUse", "Bash", "") }]
        })
        .with(FakeTool::echo("Bash"));
        scene.stage.servers = Some(Arc::new(FakeServers::default()));
        if forbidden {
            Arc::get_mut(&mut scene.stage.rules).unwrap().denies.push("mcp__git__log".into());
        }
        scene.stage.play("go").await;
        assert_eq!(scene.stage.tools[0].count(), usize::from(!forbidden));
        assert!(text_of(&results(&scene.stage.requests()[1])[0]).contains(words));
    }
}
