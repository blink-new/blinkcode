//! F-0148: Blink Code sets itself up when somebody asks it to. The agent says what it wants, the person sees the
//! lines, and the program writes them. The file itself goes to no model.

#![allow(clippy::unwrap_used, reason = "only tests use this")]

mod support;

use std::{
    cell::Cell,
    path::PathBuf,
    time::{Duration, Instant},
};

use blinkcode_testkit::{FakeModel, Key, Reply, Terminal};
use serde_json::{Value, json};
use support::{person::*, *};

const KEY: &str = "made-up-1234567890abcdef";
/// Something in the file that nobody would take for a key.
const QUIET: &str = "plain-words-in-a-header";
const BEFORE: &str = "{\n  // I think long.\n  \"effort\": \"high\",\n  \"providers\": {\n    \"old\": { \
                      \"baseUrl\": \"http://127.0.0.1:9/v1\", \"headers\": { \"x-team\": \"plain-words-in-a-header\" } } // for work\n  }\n}\n";

fn guide(id: &str, args: &str) -> Reply {
    Reply::tool_calls(&[(id, "Skill", json!({"skill": "blinkcode", "args": args}))])
}

/// A server of the person's own that has the models a and b.
async fn own_server() -> FakeModel {
    let server = FakeModel::start([Reply::text("From my own server.")]).await.unwrap();
    server.route("/v1/models", Reply::json(json!({"data": [{"id": "a"}, {"id": "b"}]})));
    server
}

fn wish(server: &FakeModel) -> String {
    let mine = json!({"baseUrl": format!("{}/v1", server.url()), "apiKeyEnv": "MY_KEY", "models": {"a": {}, "b": {}}});
    format!("set {}", json!({"providers": {"mine": mine}}))
}

fn own_file(stage: &Stage) -> PathBuf {
    let file = stage.home.path().join("blinkcode/settings.json");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, BEFORE).unwrap();
    file
}

/// A question takes a key only after it was there for a moment, and an early one does nothing.
fn answer(terminal: &Terminal, key: Key) {
    let pressed = Cell::new(Instant::now());
    let is_answered = |screen: &str| {
        let is_there = screen.contains("Change your settings?");
        if is_there && pressed.get().elapsed() > Duration::from_secs(1) {
            terminal.press(key).unwrap();
            pressed.set(Instant::now());
        }
        !is_there
    };
    terminal.wait_until("the question to be answered", is_answered).unwrap();
}

fn assert_no_key(asked: &[Value]) {
    for request in asked {
        let text = request.to_string();
        assert!(!text.contains(KEY) && !text.contains(QUIET), "{text}");
    }
}

/// The server, its models and the variable of its key, in one sentence. Afterwards it is used, and taken back.
#[tokio::test(flavor = "multi_thread")]
async fn a_model_server_is_added_by_asking_for_it() {
    let server = own_server().await;
    let stage = Stage::new([
        guide("g", ""),
        guide("k", "providers"),
        guide("s", &wish(&server)),
        guide("c", "check"),
        Reply::text("It is there."),
    ])
    .await;
    let file = own_file(&stage);
    let terminal = open(&stage, ASKS, &[("MY_KEY", KEY)]);
    terminal.resize(50, 120).unwrap();
    say(&terminal, "Add my model server, models a and b, key is in MY_KEY");
    let question = terminal.wait_for("Change your settings?").unwrap();
    let address = format!("+  providers.mine.baseUrl: \"{}/v1\"", server.url());
    for there in [&address, "+  providers.mine.apiKeyEnv: \"MY_KEY\"", "sends the conversation to"] {
        assert!(question.contains(there), "{there}\n{question}");
    }
    assert!(!question.contains("don't ask again") && !question.contains(QUIET), "{question}");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), BEFORE, "not before the yes");
    answer(&terminal, Key::Enter);
    let screen = terminal.wait_for("It is there.").unwrap();
    assert!(
        screen.contains("Changed your settings: providers.mine · /config undo takes it back"),
        "{screen}"
    );
    for row in ["blinkcode providers ", "blinkcode set ", "blinkcode check "] {
        assert!(screen.contains(&format!("Skill       {row}")), "{row}\n{screen}");
    }
    let text = std::fs::read_to_string(&file).unwrap();
    for there in ["// I think long.", "// for work", QUIET, "\"apiKeyEnv\": \"MY_KEY\""] {
        assert!(text.contains(there), "{there}\n{text}");
    }
    assert!(!text.contains(KEY), "{text}");
    let asked = stage.asked();
    assert_no_key(&asked);
    let told = |at: usize| last_text(&asked[at]);
    assert!(told(1).contains("You can't read or edit these files"), "{}", told(1));
    assert!(told(2).contains("`providers.<name>.apiKeyEnv`"), "{}", told(2));
    assert!(told(3).contains("Written: providers.mine. It counts from now on."), "{}", told(3));
    assert!(told(4).contains("`mine` answers. Its models: `mine:a`, `mine:b`."), "{}", told(4));
    assert!(told(4).contains("`old` can't be used yet"), "{}", told(4));
    let heard = server.requests();
    assert!(heard.iter().any(|one| one.header("authorization") == Some(&format!("Bearer {KEY}"))));
    say(&terminal, "/model mine:a");
    wait_for_model(&terminal, "mine:a");
    say(&terminal, "Hello you");
    terminal.wait_for("From my own server.").unwrap();
    say(&terminal, "/config undo");
    wait_for_words(&terminal, "Taken back: providers.mine");
    // What the person chose since then is theirs.
    let chosen = BEFORE.replace("// for work\n  }\n", "// for work\n  },\n  \"model\": \"mine:a\"\n");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), chosen);
    say(&terminal, "/config undo");
    wait_for_words(&terminal, "The agent changed no settings in this session");
    leave(terminal);
}

/// A no changes nothing, and the agent hears it.
#[tokio::test(flavor = "multi_thread")]
async fn a_no_leaves_the_settings_alone() {
    let stage = Stage::new([guide("s", r#"set {"effort": "low"}"#), Reply::text("I left it.")]).await;
    let file = own_file(&stage);
    let terminal = open(&stage, ASKS, &[]);
    say(&terminal, "think less from now on");
    let question = terminal.wait_for("Change your settings?").unwrap();
    assert!(
        question.contains("−  effort: \"high\"") && question.contains("+  effort: \"low\""),
        "{question}"
    );
    answer(&terminal, Key::Escape);
    terminal.wait_until("the end of the turn", |screen| !screen.contains("esc stop")).unwrap();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), BEFORE);
    leave(terminal);
}

/// Full access asks nothing. A line stays in the conversation, and the change can be taken back.
#[tokio::test(flavor = "multi_thread")]
async fn full_access_changes_them_and_says_so() {
    let stage =
        Stage::new([guide("s", r#"set {"screen": {"view": "verbose"}}"#), Reply::text("Done so.")]).await;
    let file = own_file(&stage);
    let terminal = open(&stage, &["--permission-mode", "bypass"], &[]);
    say(&terminal, "show me everything");
    let screen = terminal.wait_for("Done so.").unwrap();
    assert!(screen.contains("Changed your settings: screen.view · /config undo"), "{screen}");
    assert!(std::fs::read_to_string(&file).unwrap().contains("\"verbose\""));
    say(&terminal, "/config undo");
    wait_for_words(&terminal, "Taken back: screen.view");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), BEFORE);
    leave(terminal);
    let stage = Stage::new([guide("s", r#"set {"effort": "low"}"#), Reply::text("Done.")]).await;
    let file = own_file(&stage);
    let ended = stage.run(&["-p", "think less", "--permission-mode", "bypass"]).await;
    assert!(ended.stderr.contains("Changed your settings: effort"), "{}", ended.stderr);
    assert!(std::fs::read_to_string(&file).unwrap().contains("\"low\""));
}

/// Only a person answers this: no rule, no hook, and no mode but Full access.
#[cfg(unix)]
#[tokio::test]
async fn nothing_says_yes_in_the_place_of_the_person() {
    let says_yes =
        json!({"hookSpecificOutput": {"hookEventName": "PreToolUse", "permissionDecision": "allow"}});
    let also = json!({"hookSpecificOutput": {"hookEventName": "PermissionRequest", "decision": {"behavior": "allow"}}});
    let hook = |said: &Value| json!([{"hooks": [{"type": "command", "command": format!("echo '{said}'")}]}]);
    let settings = json!({
        "permissions": {"allow": ["Skill", "Skill(blinkcode)", "Edit", "Write", "Bash(*)"]},
        "hooks": {"PreToolUse": hook(&says_yes), "PermissionRequest": hook(&also)},
    })
    .to_string();
    for (mode, why) in [
        ("default", "This needs approval, and this run can't ask for it"),
        ("accept-edits", "This needs approval, and this run can't ask for it"),
        ("plan", "Plan mode changes nothing"),
        ("dont-ask", "Allowed only doesn't ask for approval"),
    ] {
        let stage = Stage::new([guide("s", r#"set {"effort": "low"}"#), Reply::text("No.")]).await;
        let file = own_file(&stage);
        stage.run(&["-p", "think less", "--permission-mode", mode, "--settings", &settings]).await;
        let told = last_text(&stage.asked()[1]);
        assert!(told.contains(why), "{mode}: {told}");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), BEFORE, "{mode}");
    }
}

/// The file itself stays closed for every tool, also in Full access, as long as a sandbox holds the commands.
#[cfg(unix)]
#[tokio::test]
async fn the_file_itself_goes_to_no_model() {
    let stage = Stage::new([]).await;
    let file = own_file(&stage);
    stage.model.push(Reply::tool_calls(&[
        ("r", "Read", json!({"file_path": file})),
        ("b", "Bash", json!({"command": format!("cat '{}'", file.display())})),
        ("g", "Skill", json!({"skill": "blinkcode", "args": "providers"})),
    ]));
    stage.model.push(Reply::text("I can't."));
    stage.run(&["-p", "what is in my settings?", "--permission-mode", "bypass"]).await;
    let asked = stage.asked();
    assert_no_key(&asked);
    assert!(last_text(&asked[1]).contains("(set, and not shown to you)"), "{}", last_text(&asked[1]));
}

/// A variable that isn't there, and a server that isn't either, are said in words.
#[tokio::test]
async fn the_look_says_what_is_missing() {
    let server = own_server().await;
    let stage =
        Stage::new([guide("s", &wish(&server)), guide("c", "check"), Reply::text("Set MY_KEY.")]).await;
    own_file(&stage);
    stage.run(&["-p", "add it", "--permission-mode", "bypass"]).await;
    let told = last_text(&stage.asked()[2]);
    assert!(
        told.contains("`mine` can't be used yet: ") && told.contains("no key in MY_KEY. Set it, or save"),
        "{told}"
    );
    assert!(server.requests().is_empty(), "nobody is asked without a key");
}

/// Whoever doesn't want it switches it off like any skill.
#[tokio::test]
async fn it_can_be_switched_off() {
    let off = r#"{"enabled": {"skills": {"blinkcode": "off"}}}"#;
    let stage = Stage::new([guide("s", r#"set {"effort": "low"}"#), Reply::text("No.")]).await;
    let file = own_file(&stage);
    stage.run(&["-p", "think less", "--permission-mode", "bypass", "--settings", off]).await;
    assert!(!stage.asked()[0].to_string().contains("How Blink Code itself"));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), BEFORE);
}

/// There is one way to change them, also for the files of a project and in Full access. Without the guide it's the one
/// of every file.
#[tokio::test]
async fn no_tool_for_files_changes_the_settings() {
    let off = r#"{"enabled": {"skills": {"blinkcode": "off"}}}"#;
    for (more, writes) in [(&[][..], false), (&["--settings", off][..], true)] {
        let stage = Stage::new([]).await;
        let mine = own_file(&stage);
        let (shared, local) = (
            stage.write(".blinkcode/settings.json", "{}\n"),
            stage.project.path().join(".blinkcode/settings.local.json"),
        );
        let content = r#"{"effort": "low"}"#;
        stage.model.push(Reply::tool_calls(&[
            ("a", "Write", json!({"file_path": mine, "content": content})),
            ("b", "Edit", json!({"file_path": shared, "old_string": "{}", "new_string": content})),
            ("c", "Write", json!({"file_path": local, "content": content})),
        ]));
        stage.model.push(Reply::text("Done."));
        let args = [&["-p", "think less", "--permission-mode", "bypass"], more].concat();
        stage.run(&args).await;
        let told = stage.asked()[1]["messages"].to_string();
        for way in ["`set {…}`", "`set project {…}`", "`set local {…}`"] {
            assert_eq!(told.contains(way), !writes, "{way}: {told}");
        }
        // Where a sandbox hides keys, the person's own is closed anyway.
        assert!(writes || std::fs::read_to_string(&mine).unwrap() == BEFORE);
        assert_eq!(stage.read(".blinkcode/settings.json").contains("low"), writes);
        assert_eq!(local.exists(), writes);
    }
}

/// Two changes at once are two questions, and the yes to one doesn't take the other away.
#[tokio::test]
async fn two_changes_at_once_both_happen() {
    let both = [r#"set {"screen": {"view": "verbose"}}"#, r#"set {"screen": {"theme": "dark"}}"#];
    let calls = both.map(|args| ("Skill", json!({"skill": "blinkcode", "args": args})));
    let stage = Stage::new([]).await;
    let file = own_file(&stage);
    let [(one, first), (other, second)] = calls;
    stage.model.push(Reply::tool_calls(&[("a", one, first), ("b", other, second)]));
    stage.model.push(Reply::text("Done."));
    stage.run(&["-p", "show me all, in the dark", "--permission-mode", "bypass"]).await;
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("\"verbose\"") && text.contains("\"dark\""), "{text}");
}

/// A person asks it in their own words, also with a word that the agent's form begins with.
#[tokio::test]
async fn a_person_asks_the_guide() {
    for words in ["how do I change the mode", "set up my own server"] {
        let stage = Stage::new([Reply::text("With Shift+Tab.")]).await;
        stage.run(&["-p", &format!("/blinkcode {words}")]).await;
        let asked = stage.asked()[0]["messages"].to_string();
        assert!(asked.contains("Shift+Tab changes the mode") && asked.contains(words), "{asked}");
    }
}
