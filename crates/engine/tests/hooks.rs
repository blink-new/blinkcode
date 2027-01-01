//! Hooks of the person: real programs, run at the moments of a session.
#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "only tests use this")]

mod support;

use std::{path::Path, sync::Arc, time::Duration};

use blinkcode_api::{ModelError, ToolOutput};
use blinkcode_engine::{Hook, HookAction, HookCommand, Hooks, StartHook, Started};
use blinkcode_net::{Net, Settings};
use blinkcode_protocol::{Command, Event, EventBody, HookOutcome, PermissionMode, TurnOutcome};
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
        hint: None,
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
    assert!(refused.is_error && text_of(refused).contains("A hook blocked this call"));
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
    assert_eq!(after[0]["tool_response"]["content"], r#"{"command":"ls"}"#);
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

/// A rule under `ask` still asks when a hook has said yes before the call: that one says yes to everything. The hook for
/// the question itself knows what it is asked.
#[tokio::test]
async fn a_rule_that_asks_is_answered_only_by_a_hook_for_the_question() {
    let before = json!({"hookSpecificOutput": {"permissionDecision": "allow"}});
    let asked = json!({"hookSpecificOutput": {"decision": {"behavior": "allow"}}});
    for (event, answer, runs) in [("PreToolUse", &before, 0), ("PermissionRequest", &asked, 1)] {
        let mut scene = Scene::new([call(&[("c1", "Push", "{}")]), say("done")], |folder| {
            vec![saving(event, "*", &folder.join("x"), answer)]
        })
        .with(FakeTool::echo("Push"));
        scene.stage.attended = false;
        scene.stage.rules.asks.lock().unwrap().push("Push".into());
        scene.stage.play("go").await;
        assert_eq!((scene.stage.tools[0].count(), scene.told("x").len()), (runs, 1), "{event}");
    }
}

/// Somebody is there and wants no questions about calls. A hook for the question is asked all the same.
#[tokio::test]
async fn a_call_is_refused_instead_of_asked_about_only_after_the_hooks() {
    let yes = json!({"hookSpecificOutput": {"decision": {"behavior": "allow"}}});
    for (answer, runs) in [(&json!({}), 0), (&yes, 1)] {
        let mut scene = Scene::new([bash("ls"), say("done")], |folder| {
            vec![saving("PermissionRequest", "*", &folder.join("x"), answer)]
        })
        .with(FakeTool::echo("Bash"));
        std::sync::Arc::get_mut(&mut scene.stage.rules).unwrap().refuses_questions = true;
        scene.stage.rules.asks.lock().unwrap().push("Bash".into());
        let events = scene.stage.play("list").await;
        assert_eq!(count(&events, |body| matches!(body, EventBody::PermissionRequested { .. })), 0);
        assert_eq!((scene.stage.tools[0].count(), scene.told("x").len()), (runs, 1));
        let told = text_of(&results(&scene.stage.requests()[1])[0]);
        assert_eq!(told.contains("This needs approval, and a setting refuses it."), runs == 0, "{told}");
    }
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
            |event| matches!(&event.body, EventBody::Notice { text } if text.contains("Only your company's rules can grant permission")),
        );
        assert_eq!(told.count(), 1, "{event}");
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
        assert_eq!(scene.told("x")[0]["permission_suggestions"], json!(["Bash"]));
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
    let reasons: Vec<_> = events
        .iter()
        .filter_map(|event| match &event.body {
            EventBody::PromptsReturned { reason, .. } => reason.clone(),
            _ => None,
        })
        .collect();
    assert_eq!(reasons, ["A hook did not let this through: no secrets"]);
    assert!(!notices(&events).contains("no secrets"), "it is said once");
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

/// A command that needs something this computer doesn't have.
struct Lacking(&'static str);

#[async_trait::async_trait]
impl HookCommand for Lacking {
    fn shown(&self) -> String {
        self.0.into()
    }

    async fn start(&self, start: StartHook<'_>) -> Result<Started, String> {
        Line(self.0.into()).start(start).await
    }

    fn lacks(&self) -> Option<String> {
        Some("There is no Bash here.".into())
    }
}

/// F-0297: what a hook that fails may lack is said, once for all of them, and never about one that works.
#[tokio::test]
async fn what_a_hook_lacks_is_said_once() {
    for (command, said) in [("exit 1", 1), ("true", 0)] {
        let lacking =
            Hook { action: HookAction::Command(Arc::new(Lacking(command))), ..hook("PreToolUse", "", "") };
        let scene = Scene::new([bash("ls"), bash("ls -a"), say("done")], |_| vec![lacking.clone(), lacking])
            .with(FakeTool::echo("Bash"));
        let events = scene.stage.play("go").await;
        assert_eq!(notices(&events).matches("There is no Bash here.").count(), said, "{}", notices(&events));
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
                saving("StopFailure", "payment", &folder.join("fail"), &json!({})),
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

/// A hook that nobody waits for belongs to its session and ends with it, also when the program goes on with
/// another one.
#[tokio::test]
async fn no_hook_outlives_its_session() {
    for in_background in [false, true] {
        let scene = Scene::new([], |folder| {
            let runs = format!("echo $$ > {0}/new; mv {0}/new {0}/pid; exec sleep 600", folder.display());
            vec![Hook { in_background, ..hook("SessionStart", "", &runs) }]
        });
        let session = scene.stage.start();
        let waits = Duration::from_millis(20);
        let pid = async {
            loop {
                match std::fs::read_to_string(scene.folder.path().join("pid")) {
                    Ok(pid) => break pid.trim().to_owned(),
                    Err(_) => tokio::time::sleep(waits).await,
                }
            }
        };
        let pid = tokio::time::timeout(HANGS, pid).await.expect("the hook starts");
        session.send(Command::Shutdown).await;
        let end = async { while session.next_event().await.is_some() {} };
        tokio::time::timeout(HANGS, end).await.expect("it holds up the end for a moment only");

        let is_there =
            || std::process::Command::new("kill").args(["-0", &pid]).output().unwrap().status.success();
        let gone = async {
            while is_there() {
                tokio::time::sleep(waits).await;
            }
        };
        let gone = tokio::time::timeout(HANGS, gone).await;
        if gone.is_err() {
            std::process::Command::new("kill").arg(&pid).status().unwrap();
        }
        assert!(gone.is_ok(), "it still runs, in the background: {in_background}");
    }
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
            EventBody::PromptsReturned { prompts, .. } => Some(format!("{prompts:?}")),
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
    assert!(notices(&events).contains("PostToolBatch failed"));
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

/// AGENT-086: whatever an agent waits for, a stop of the person ends it, and its end is told.
#[tokio::test]
async fn a_stopped_agent_ends_whatever_it_waits_for() {
    let silent = || Script::raw([words("Let me see")]).then_hang();
    let later = ModelError::Unavailable {
        message: "busy".into(),
        retry_after: Some(Duration::from_secs(3_000)),
        status: Some(529),
    };
    let inner = |behind: bool| task(json!({"prompt": "inner job", "run_in_background": behind}));
    let hangs = |event: &str, tool: &str| vec![hook(event, tool, "sleep 600")];
    type Waits = fn(&EventBody) -> bool;
    let (speaks, runs, asks): (Waits, Waits, Waits) = (
        |body| matches!(body, EventBody::TextDelta { text } if text == "Let me see"),
        // That of the main agent starts it, and then it isn't there yet.
        |body| matches!(body, EventBody::ToolStarted { call, .. } if call.name != "Task"),
        |body| matches!(body, EventBody::HookStarted { .. }),
    );
    let cases: [(&str, Vec<Script>, Vec<Hook>, Waits); 9] = [
        ("a model that says nothing more", vec![silent()], vec![], speaks),
        ("the pause before it asks again", vec![refuse(later)], vec![], |body| {
            matches!(body, EventBody::Retrying { .. })
        }),
        ("a command that doesn't hear it", vec![bash("ls")], vec![], runs),
        ("the hook at its start", vec![say("never")], hangs("SubagentStart", ""), asks),
        ("the hook before a call", vec![bash("ls")], hangs("PreToolUse", "Bash"), asks),
        ("the hook after a call", vec![call(&[("e", "Echo", "{}")])], hangs("PostToolUse", "Echo"), asks),
        ("the hook at its end", vec![say("done")], hangs("SubagentStop", ""), asks),
        ("an agent of its own", vec![inner(false)], vec![], speaks),
        (
            "an agent of its own in the background",
            vec![inner(true), say("I wait")],
            vec![],
            |body| matches!(body, EventBody::MessageAdded { message } if message.plain_text() == "I wait"),
        ),
    ];
    for (what, scripts, hooks, waits) in cases {
        let mut scene = Scene::new([task(json!({"prompt": "outer job"})), say("ok")], |_| hooks);
        scene.stage.more_tools.push(Arc::new(Task::new()));
        scene.stage.agents.limits.depth = 2;
        let scene = scene.with(FakeTool::echo("Bash").takes(HANGS)).with(FakeTool::echo("Echo"));
        when(&scene.stage, "inner job", [silent()]);
        when(&scene.stage, "outer job", scripts);
        let session = scene.stage.start();
        session.send(prompt_of("go")).await;
        wait_for(&session, what, waits).await;
        session.send(Command::AgentStop { agent_id: "a1".into() }).await;
        let is_end = |body: &EventBody| matches!(body, EventBody::AgentFinished { id, .. } if id == "a1");
        let end = tokio::time::timeout(HANGS / 3, wait_for(&session, what, is_end)).await;
        assert!(end.is_ok(), "it goes on: {what}");
        assert_eq!(outcome(&until_turn_ends(&session).await), TurnOutcome::Done, "{what}");
        session.send(Command::Shutdown).await;
    }
}
