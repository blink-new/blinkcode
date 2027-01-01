//! A server of one's own is connected: on the pages, in a session, and by a script.

#![cfg(target_os = "linux")]
#![allow(clippy::unwrap_used, reason = "a test that can't start its program should fail")]

mod support;

use blinkcode_testkit::look::is_idle;
use blinkcode_testkit::{FakeModel, Key, Reply, Terminal};
use serde_json::{Value, json};
use support::{person::*, *};

const KEY_OF_SERVER: &str = "sk-of-my-server";
const ALONE: [(&str, &str); 3] =
    [("BLINK_API_KEY", ""), ("BLINKCODE_MODEL", ""), ("OLLAMA_HOST", "http://127.0.0.1:9")];

/// A server that speaks Chat Completions and has these models. It takes every key.
async fn server(models: &[&str]) -> FakeModel {
    let server = FakeModel::start([]).await.unwrap();
    for path in ["/v1/responses", "/v1/messages", "/anthropic/v1/messages", "/model/info"] {
        server.route(path, Reply::error(404, json!({})));
    }
    if models.is_empty() {
        server.route("/v1/models", Reply::error(404, json!({})));
    } else {
        server.route("/v1/models", list(models));
    }
    server
}

fn list(models: &[&str]) -> Reply {
    let rows: Vec<Value> =
        models.iter().map(|id| json!({"id": id, "object": "model", "max_model_len": 32768})).collect();
    Reply::json(json!({"object": "list", "data": rows}))
}

/// Each look asks Chat Completions once with nothing, and hears what is missing.
fn is_looked_at(server: &FakeModel) {
    server.push(Reply::error(400, json!({"error": {"message": "messages is required"}})));
}

fn no_key() -> Reply {
    Reply::error(401, json!({"error": {"message": "Unauthorized"}}))
}

fn saved(stage: &Stage) -> Value {
    let path = stage.home.path().join("blinkcode/settings.json");
    let Ok(text) = std::fs::read_to_string(path) else { return Value::Null };
    let mut all: Value = serde_json::from_str(&text).unwrap();
    // Each file of settings has it.
    all.as_object_mut().unwrap().remove("$schema");
    all
}

fn address(server: &FakeModel) -> String {
    server.url().trim_start_matches("http://").to_owned()
}

/// Right behind a paste or the Enter before, one means nothing.
fn enter_until(terminal: &Terminal, next: &str) {
    let goes_on = |screen: &str| {
        screen.contains(next) || {
            terminal.press(Key::Enter).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(150));
            false
        }
    };
    terminal.wait_until(next, goes_on).unwrap();
}

/// Whoever runs CLIProxyAPI pastes its key, and that is all: it is found, and named after itself.
#[tokio::test(flavor = "multi_thread")]
async fn a_proxy_on_this_computer_is_found_and_wants_only_its_key() {
    let (stage, server) = (Stage::new([]).await, server(&["claude-opus-5-6"]).await);
    server.route("/", Reply::json(json!({"message": "CLI Proxy API Server"})));
    server.route("/v1/models", no_key());
    let here = ("BLINKCODE_TEST_PROXY", server.url());
    let terminal = open(&stage, &[], &[&ALONE[..], &[here]].concat());
    terminal.wait_for("CLIProxyAPI is running on this computer").unwrap();
    terminal.type_text("4").unwrap();
    let screen = terminal.wait_for("CLIProxyAPI is running there. Enter connects it.").unwrap();
    assert!(screen.contains(server.url()), "{screen}");
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("needs a key").unwrap();
    terminal.paste(KEY_OF_SERVER).unwrap();
    terminal.wait_for("15 characters, not shown").unwrap();
    server.route(
        "/v1/models",
        Reply::json(json!({"data": [{"id": "claude-opus-5-6"}, {"id": "gpt-image-2"}]})),
    );
    is_looked_at(&server);
    enter_until(&terminal, "Which models do you want to use?");
    assert!(!terminal.screen().contains("gpt-image-2"), "{}", terminal.screen());
    terminal.type_text("opus ").unwrap();
    terminal.wait_for("1 chosen").unwrap();
    enter_until(&terminal, "What should it be called?");
    terminal.wait_for("cliproxyapi").unwrap();
    enter_until(&terminal, "Try \"");
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    assert_eq!(leave(terminal), 0);
    assert_eq!(saved(&stage)["model"], "cliproxyapi:claude-opus-5-6");

    // The next time it is connected already, and nobody is told twice.
    let terminal = open(&stage, &["connect"], &[&ALONE[..], &[here]].concat());
    terminal.wait_for("Your servers").unwrap();
    terminal.press(Key::Down).unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("Where is your server?").unwrap();
    assert!(!terminal.screen().contains("is running there"), "{}", terminal.screen());
}

/// The usual ports are asked only for a page that wants an address. Who works, runs a script or has no key hears of
/// nothing of that.
#[tokio::test(flavor = "multi_thread")]
async fn no_session_looks_for_a_proxy_by_itself() {
    let (stage, proxy) = (Stage::new([Reply::text("One."), Reply::text("Two.")]).await, server(&[]).await);
    proxy.route("/", Reply::json(json!({"message": "CLI Proxy API Server"})));
    let here = ("BLINKCODE_TEST_PROXY", proxy.url());
    let terminal = open(&stage, &[], &[here]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    say(&terminal, "hi");
    terminal.wait_for("One.").unwrap();
    terminal.type_text("/model ").unwrap();
    terminal.wait_for("Choose a model").unwrap();
    drop(terminal);
    for signed_in in [true, false] {
        let mut script = stage.command(&["-p", "hi"]);
        script.env(here.0, here.1);
        if !signed_in {
            script
                .env_remove("BLINK_API_KEY")
                .env_remove("BLINKCODE_MODEL")
                .env("OLLAMA_HOST", "http://127.0.0.1:9");
        }
        assert_eq!(stage.end(script, None).await.code == Some(0), signed_in);
    }
    assert!(
        proxy.requests().is_empty(),
        "{:?}",
        proxy.requests().iter().map(|one| &one.path).collect::<Vec<_>>()
    );
}

/// From nothing to the first answer: where it is, its key, two of its models, and a name.
#[tokio::test(flavor = "multi_thread")]
async fn the_pages_lead_to_an_answer_of_the_server() {
    let (stage, server) = (Stage::new([]).await, server(&["small"]).await);
    server.route("/v1/models", no_key());
    let terminal = open(&stage, &[], &ALONE);
    terminal.wait_for("How do you want to connect?").unwrap();
    terminal.type_text("4").unwrap();
    terminal.wait_for("Where is your server?").unwrap();
    terminal.type_text(&address(&server)).unwrap();
    enter_until(&terminal, &format!("{} needs a key", address(&server)));
    terminal.paste(KEY_OF_SERVER).unwrap();
    terminal.wait_for("15 characters, not shown").unwrap();
    server.route("/v1/models", list(&["small", "claude-large", "gpt-middle", "bad\u{1b}[2Jone"]));
    is_looked_at(&server);
    enter_until(&terminal, "Which models do you want to use?");
    let screen = terminal.screen();
    assert!(screen.contains("Anthropic") && screen.contains("33k"), "{screen}");
    assert!(!screen.contains("bad"), "{screen}");
    terminal.type_text("small ").unwrap();
    terminal.wait_for("1 chosen").unwrap();
    terminal.press(Key::Escape).unwrap();
    terminal.type_text("gpt ").unwrap();
    terminal.wait_for("2 chosen").unwrap();
    enter_until(&terminal, "What should it be called?");
    terminal.wait_for("local").unwrap();
    enter_until(&terminal, "Try \"");
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    server.push(Reply::text("Hello."));
    say(&terminal, "hi");
    terminal.wait_for("Hello.").unwrap();
    let asked = server.requests().into_iter().rfind(|one| one.path == "/v1/chat/completions").unwrap();
    assert_eq!(asked.header("authorization"), Some(&*format!("Bearer {KEY_OF_SERVER}")));
    assert_eq!(asked.body["model"], "gpt-middle");
    let raw = String::from_utf8_lossy(&terminal.raw_output()).into_owned();
    assert!(!raw.contains(KEY_OF_SERVER), "a key is never shown");
    assert!(raw.contains("local is connected."), "it is said");
    assert_eq!(leave(terminal), 0);
    let entry = json!({
        "name": "local", "baseUrl": format!("{}/v1", server.url()), "models": {"gpt-middle": {}, "small": {}},
    });
    assert_eq!(saved(&stage), json!({"providers": {"local": entry}, "model": "local:gpt-middle"}));
}

/// A mistake in the address keeps what was typed, Esc leads to the page before, and nothing is left behind.
#[tokio::test(flavor = "multi_thread")]
async fn a_mistake_can_be_put_right_and_esc_changes_nothing() {
    let (stage, server) = (Stage::new([]).await, server(&["small"]).await);
    let terminal = open(&stage, &["connect", "http://127.0.0.1:9"], &ALONE);
    terminal.wait_for("Where is your server?").unwrap();
    let screen = terminal.wait_for("http://127.0.0.1:9").unwrap();
    assert!(!screen.contains("settings"), "{screen}");
    is_looked_at(&server);
    // It takes the place of the wrong one.
    terminal.paste(server.url()).unwrap();
    enter_until(&terminal, "Which models do you want to use?");
    terminal.press(Key::Escape).unwrap();
    terminal.wait_for("Where is your server?").unwrap();
    terminal.press(Key::Escape).unwrap();
    terminal.wait_for("Nothing was changed.").unwrap();
    assert_eq!(saved(&stage), Value::Null);
}

/// Without a list one names a model and says how much it reads, or that nobody knows.
#[tokio::test(flavor = "multi_thread")]
async fn a_server_without_a_list_is_asked_for_a_model_by_its_id() {
    for (choice, known) in [("6", json!({})), ("1", json!({"contextWindow": 32768}))] {
        let (stage, server) = (Stage::new([]).await, server(&[]).await);
        is_looked_at(&server);
        let terminal = open(&stage, &["connect", server.url()], &ALONE);
        terminal.wait_for("What is the id of the model?").unwrap();
        terminal.type_text("qwen9").unwrap();
        enter_until(&terminal, "How much can qwen9 read at once?");
        terminal.type_text(choice).unwrap();
        terminal.wait_for("What should it be called?").unwrap();
        terminal.press(Key::Ctrl('u')).unwrap();
        terminal.type_text("mine").unwrap();
        enter_until(&terminal, "New sessions use mine:qwen9.");
        assert_eq!(saved(&stage)["providers"]["mine"]["models"], json!({"qwen9": known}));
    }
}

/// A curl example can stand behind `/connect`, too, and no key of it gets into the file with the earlier prompts.
#[tokio::test(flavor = "multi_thread")]
async fn a_key_behind_the_command_is_not_remembered() {
    let (stage, server) = (Stage::new([]).await, server(&["small", "large"]).await);
    let terminal = open(&stage, &[], &[]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    is_looked_at(&server);
    let line = format!(
        "/connect curl {}/v1/chat/completions -H 'Authorization: Bearer {KEY_OF_SERVER}' -d '{{\"model\": \"large\"}}'",
        server.url()
    );
    terminal.type_text(&line).unwrap();
    terminal.wait_for("large\"}'").unwrap();
    enter_until(&terminal, "key pasted, not shown, model large");
    enter_until(&terminal, "✓ large");
    enter_until(&terminal, "What should it be called?");
    enter_until(&terminal, "Try \"");
    wait_for_model(&terminal, "large");
    say(&terminal, "remember this");
    terminal.wait_for("remember this").unwrap();
    assert_eq!(leave(terminal), 0);
    let history = stage.home.path().join("blinkcode/data/history.jsonl");
    let history = std::fs::read_to_string(history).unwrap();
    assert!(history.contains("remember this") && !history.contains(KEY_OF_SERVER), "{history}");
}

/// In a session it goes on with the new model at once, and sessions after it begin as before.
#[tokio::test(flavor = "multi_thread")]
async fn in_a_session_the_new_server_answers_at_once() {
    let (stage, server) = (Stage::new([]).await, server(&["small"]).await);
    let terminal = open(&stage, &[], &[]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    is_looked_at(&server);
    say(&terminal, &format!("/connect {}", address(&server)));
    terminal.wait_for("Which models do you want to use?").unwrap();
    enter_until(&terminal, "What should it be called?");
    enter_until(&terminal, "Try \"");
    wait_for_model(&terminal, "small");
    server.push(Reply::text("From your own."));
    say(&terminal, "hi");
    terminal.wait_for("From your own.").unwrap();
    assert_eq!(leave(terminal), 0);
    assert_eq!(saved(&stage).get("model"), None, "the usual model is somebody's choice");
}

/// The same without a question: what is missing is named, and nothing is saved before all is known.
#[tokio::test(flavor = "multi_thread")]
async fn a_script_connects_it_in_one_line_and_takes_it_out_again() {
    let (stage, server) = (Stage::new([]).await, server(&["small", "large"]).await);
    let url = server.url().to_owned();
    let start = ["connect", &url, "--name", "llm"];
    server.route("/v1/models", no_key());
    let needs = stage.run(&[&start[..], &["--model", "small"]].concat()).await;
    assert_eq!(needs.code, Some(3), "{}", needs.stderr);
    assert!(needs.stderr.contains("--with-key") && needs.stderr.contains("Nothing was changed."));
    server.route("/v1/models", list(&["small", "large"]));
    is_looked_at(&server);
    let which = stage.run(&start).await;
    assert_eq!(which.code, Some(2), "{}", which.stderr);
    assert!(which.stderr.contains("Choose with --model: small, large"), "{}", which.stderr);
    assert_eq!(saved(&stage), Value::Null);

    // Without a keychain the key would be lost, and the script would go on without it.
    is_looked_at(&server);
    let lost = [&start[..], &["--model", "small", "--with-key"]].concat();
    let lost = stage.run_with_stdin(&lost, KEY_OF_SERVER).await;
    assert_eq!(lost.code, Some(1), "{}", lost.stderr);
    assert!(lost.stderr.contains("add --save-in-file"), "{}", lost.stderr);
    assert_eq!(saved(&stage), Value::Null);

    is_looked_at(&server);
    let more = ["--model", "small", "--context", "32k", "--with-key", "--save-in-file"];
    let done = stage.run_with_stdin(&[&start[..], &more].concat(), KEY_OF_SERVER).await;
    assert_eq!(done.code, Some(0), "{}", done.stderr);
    assert!(done.stdout.contains("llm is connected. It is saved in your settings, its key in a file"));
    assert!(done.stdout.contains("blinkcode --model llm:small"), "{}", done.stdout);
    let entry =
        json!({"name": "llm", "baseUrl": format!("{url}/v1"), "models": {"small": {"contextWindow": 32000}}});
    assert_eq!(saved(&stage), json!({"providers": {"llm": entry}}));
    let keys = stage.home.path().join("blinkcode/data/provider-keys.json");
    assert!(std::fs::read_to_string(&keys).unwrap().contains(KEY_OF_SERVER));
    server.push(Reply::text("It works."));
    let answer = stage.run(&["-p", "hi", "--model", "llm:small"]).await;
    assert_eq!((answer.code, answer.stdout.trim()), (Some(0), "It works."), "{}", answer.stderr);

    let again = stage.run(&[&start[..], &["--model", "large"]].concat()).await;
    assert_eq!(again.code, Some(2), "one that is there is not overwritten: {}", again.stderr);
    let removed = stage.run(&["connect", "--remove", "llm"]).await;
    assert_eq!(removed.code, Some(0), "{}", removed.stderr);
    assert!(!std::fs::read_to_string(&keys).unwrap().contains(KEY_OF_SERVER));
    assert_eq!(saved(&stage)["providers"].get("llm"), None);
}

/// Before anything is sent: not the address alone, and no key.
#[tokio::test(flavor = "multi_thread")]
async fn what_the_company_does_not_allow_is_asked_nothing() {
    let (stage, server) = (Stage::new([]).await, server(&["small"]).await);
    let company = tempfile::tempdir().unwrap();
    let policy = json!({"policy": {"allowedProviders": ["blink", "openai"]}});
    std::fs::write(company.path().join("managed.json"), policy.to_string()).unwrap();
    let rule = ("BLINKCODE_POLICY", company.path().to_str().unwrap());
    let terminal = open(&stage, &["connect", server.url()], &[&ALONE[..], &[rule]].concat());
    terminal.wait_for("is refused by your company").unwrap();
    terminal.press(Key::Escape).unwrap();
    terminal.wait_for("Nothing was changed.").unwrap();
    let mut script = stage.command(&["connect", server.url(), "--name", "llm", "--model", "small"]);
    script.env(rule.0, rule.1);
    let refused = stage.end(script, None).await;
    assert_eq!(refused.code, Some(2), "{}", refused.stderr);
    assert!(refused.stderr.contains("the provider llm is refused by your company"), "{}", refused.stderr);
    assert_eq!((server.requests().len(), saved(&stage)), (0, Value::Null));
}

/// The settings of a server that is connected, with its key in the file.
fn is_connected(stage: &Stage, server: &FakeModel, models: &Value) {
    let home = stage.home.path().join("blinkcode");
    std::fs::create_dir_all(home.join("data")).unwrap();
    let llm = json!({"name": "llm", "baseUrl": format!("{}/v1", server.url()), "models": models});
    std::fs::write(home.join("settings.json"), json!({"providers": {"llm": llm}}).to_string()).unwrap();
    std::fs::write(home.join("data/provider-keys.json"), json!({"llm": KEY_OF_SERVER}).to_string()).unwrap();
}

fn keys(stage: &Stage) -> String {
    std::fs::read_to_string(stage.home.path().join("blinkcode/data/provider-keys.json")).unwrap()
}

/// Its models are ticked as they are, and what somebody wrote about one of them stays.
#[tokio::test(flavor = "multi_thread")]
async fn the_models_of_a_server_can_be_changed() {
    let (stage, server) = (Stage::new([]).await, server(&["small", "large"]).await);
    is_connected(&stage, &server, &json!({"small": {"contextWindow": 9000}, "old": {}}));
    is_looked_at(&server);
    let terminal = open(&stage, &["connect"], &ALONE);
    let screen = terminal.wait_for("Your servers").unwrap();
    assert!(screen.contains("1   llm") && screen.contains("2   Another server"), "{screen}");
    terminal.type_text("1").unwrap();
    terminal.wait_for("Change its models").unwrap();
    terminal.type_text("2").unwrap();
    terminal.wait_for("2 chosen").unwrap();
    terminal.type_text("old ").unwrap();
    terminal.press(Key::Escape).unwrap();
    terminal.type_text("large ").unwrap();
    terminal.wait_for("Filter  large").unwrap();
    enter_until(&terminal, "llm has 2 models now.");
    let models = json!({"small": {"contextWindow": 9000}, "large": {}});
    assert_eq!(saved(&stage)["providers"]["llm"]["models"], models);
}

/// At another address the old key is not sent, not even to ask, and it is gone from this computer.
#[tokio::test(flavor = "multi_thread")]
async fn a_key_does_not_move_to_another_address() {
    let (stage, old, new) = (Stage::new([]).await, server(&["small"]).await, server(&["small"]).await);
    is_connected(&stage, &old, &json!({"small": {}}));
    is_looked_at(&new);
    let terminal = open(&stage, &["connect", "llm"], &ALONE);
    terminal.wait_for("Change its address").unwrap();
    terminal.type_text("4").unwrap();
    terminal.wait_for("Where is your server?").unwrap();
    terminal.paste(new.url()).unwrap();
    enter_until(&terminal, &format!("llm is at {}/v1 now.", new.url()));
    assert!(!new.requests().is_empty());
    assert!(new.requests().iter().all(|request| request.header("authorization").is_none()));
    assert!(!keys(&stage).contains(KEY_OF_SERVER), "{}", keys(&stage));
    assert_eq!(saved(&stage)["providers"]["llm"]["baseUrl"], json!(format!("{}/v1", new.url())));
}

/// Where the old key may still be there, the address stays as it was: the key would go to the new one.
#[tokio::test(flavor = "multi_thread")]
async fn a_server_stays_where_it_is_when_its_old_key_can_not_be_removed() {
    let locked = ("BLINKCODE_TEST_KEYCHAIN", "locked");
    let set = ("LLM_API_KEY", KEY_OF_SERVER);
    for (reason, words) in [(locked, "can't be removed from this computer"), (set, "Unset it first.")] {
        let (stage, old, new) = (Stage::new([]).await, server(&["small"]).await, server(&["small"]).await);
        let llm = json!({"name": "llm", "baseUrl": format!("{}/v1", old.url()), "models": {"small": {}}});
        let home = stage.home.path().join("blinkcode");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(home.join("settings.json"), json!({"providers": {"llm": llm}}).to_string()).unwrap();
        is_looked_at(&new);
        let terminal = open(&stage, &["connect", "llm"], &[&ALONE[..], &[reason]].concat());
        terminal.wait_for("Change its address").unwrap();
        terminal.type_text("4").unwrap();
        terminal.wait_for("Where is your server?").unwrap();
        terminal.paste(new.url()).unwrap();
        enter_until(&terminal, words);
        assert_eq!(saved(&stage)["providers"]["llm"], llm, "{reason:?}");
        assert!(new.requests().iter().all(|request| request.header("authorization").is_none()));
    }
}

/// A key that an older server of the same name has left never goes to the new one.
#[tokio::test(flavor = "multi_thread")]
async fn a_name_that_was_used_before_brings_no_old_key() {
    let (stage, server) = (Stage::new([]).await, server(&["small"]).await);
    let data = stage.home.path().join("blinkcode/data");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(data.join("provider-keys.json"), json!({"llm": KEY_OF_SERVER}).to_string()).unwrap();
    is_looked_at(&server);
    let done = stage.run(&["connect", server.url(), "--name", "llm", "--model", "small"]).await;
    assert_eq!(done.code, Some(0), "{}", done.stderr);
    assert!(!keys(&stage).contains(KEY_OF_SERVER));
    server.push(Reply::text("No key."));
    let answer = stage.run(&["-p", "hi", "--model", "llm:small"]).await;
    assert_eq!(answer.stdout.trim(), "No key.", "{}", answer.stderr);
    assert!(server.requests().iter().all(|request| request.header("authorization").is_none()));
}

/// Nothing goes without a yes, and then the key goes too.
#[tokio::test(flavor = "multi_thread")]
async fn a_server_is_removed_after_a_yes() {
    let (stage, server) = (Stage::new([]).await, server(&["small"]).await);
    is_connected(&stage, &server, &json!({"small": {}}));
    let terminal = open(&stage, &["connect", "llm"], &ALONE);
    terminal.wait_for("Remove it").unwrap();
    terminal.type_text("5").unwrap();
    terminal.wait_for("Remove llm and its key?").unwrap();
    // What is marked keeps it.
    enter_until(&terminal, "Change its key");
    assert!(keys(&stage).contains(KEY_OF_SERVER));
    terminal.type_text("5").unwrap();
    terminal.wait_for("Remove llm and its key?").unwrap();
    terminal.type_text("2").unwrap();
    terminal.wait_for("Removed llm from your settings").unwrap();
    assert!(!keys(&stage).contains(KEY_OF_SERVER));
    assert_eq!(saved(&stage)["providers"].get("llm"), None);
    assert_eq!(server.requests().len(), 0);
}

/// In the terminal's own scrollback one page takes the place of the one before, what stood above stays, and the cursor
/// stands behind what is typed.
#[tokio::test(flavor = "multi_thread")]
async fn the_pages_in_the_scrollback_take_nothing_from_the_shell() {
    let (stage, server) = (Stage::new([]).await, server(&["small"]).await);
    let home = stage.home.path().join("blinkcode");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::write(home.join("settings.json"), json!({"screen": {"fullScreen": false}}).to_string()).unwrap();
    let script = "echo before one; echo before two; \"$BLINKCODE\" connect; echo after";
    let terminal = open_shell(&stage, script, &ALONE);
    terminal.wait_for("Where is your server?").unwrap();
    for letter in "localhorst".chars() {
        terminal.type_text(&letter.to_string()).unwrap();
    }
    for _ in 0..3 {
        terminal.press(Key::Backspace).unwrap();
    }
    terminal.wait_for("›   localho ").unwrap();
    let above = |screen: &str| {
        let rows: Vec<&str> = screen.lines().map(str::trim_end).filter(|row| !row.is_empty()).collect();
        rows.starts_with(&["before one", "before two"]) && screen.matches("Blink Code").count() == 1
    };
    let screen = terminal.screen();
    assert!(above(&screen), "{screen}");
    terminal.press(Key::Ctrl('u')).unwrap();
    is_looked_at(&server);
    terminal.type_text(&address(&server)).unwrap();
    enter_until(&terminal, "Which models do you want to use?");
    terminal.wait_until("the list below the shell's lines", above).unwrap();
    enter_until(&terminal, "What should it be called?");
    terminal.wait_until("the name below the shell's lines", above).unwrap();
    terminal.press(Key::Escape).unwrap();
    terminal.wait_for("Which models do you want to use?").unwrap();
    terminal.press(Key::Escape).unwrap();
    terminal.wait_for("Where is your server?").unwrap();
    terminal.press(Key::Escape).unwrap();
    terminal.wait_for("after").unwrap();
    let screen = terminal.screen();
    let rows: Vec<&str> = screen.lines().map(str::trim_end).filter(|row| !row.is_empty()).collect();
    assert_eq!(rows, ["before one", "before two", "Nothing was changed.", "after"], "{screen}");
}

/// With a screen reader each page is said once, and each letter that is typed.
#[tokio::test(flavor = "multi_thread")]
async fn a_screen_reader_hears_the_pages_and_answers_in_words() {
    let (stage, server) = (Stage::new([]).await, server(&["small", "large"]).await);
    let home = stage.home.path().join("blinkcode");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::write(home.join("settings.json"), json!({"screen": {"screenReader": true}}).to_string())
        .unwrap();
    is_looked_at(&server);
    let terminal = open(&stage, &["connect", server.url()], &ALONE);
    terminal.wait_for("2. large, 33k").unwrap();
    terminal.type_text("big").unwrap();
    enter_until(&terminal, "Nothing fits big.");
    terminal.type_text("1,2").unwrap();
    enter_until(&terminal, "What should it be called?");
    terminal.type_text("-too").unwrap();
    enter_until(&terminal, "New sessions use local-too:small.");
    let raw = String::from_utf8_lossy(&terminal.raw_output()).into_owned();
    assert!(!raw.contains("\u{1b}[?1049h") && !raw.contains("\u{1b}[H"), "{raw:?}");
}

/// Some gateways hand out an address with the key in it. It never gets into the settings, and goes to nobody that way.
#[tokio::test(flavor = "multi_thread")]
async fn a_key_in_the_address_is_taken_out_and_asked_for() {
    let (stage, server) = (Stage::new([]).await, server(&["small"]).await);
    let pasted = format!("{}/v1?team=7&api_key={KEY_OF_SERVER}", server.url());
    let script = stage.run(&["connect", &pasted, "--name", "llm", "--model", "small"]).await;
    assert_eq!(script.code, Some(2), "{}", script.stderr);
    assert!(script.stderr.contains("has a key in `api_key`") && script.stderr.contains("--with-key"));
    assert!(!script.stderr.contains(KEY_OF_SERVER), "{}", script.stderr);
    assert_eq!((server.requests().len(), saved(&stage)), (0, Value::Null));

    server.route("/v1/models", no_key());
    let terminal = open(&stage, &["connect", &pasted], &ALONE);
    terminal.wait_for("This address had a key in api_key").unwrap();
    let screen = terminal.wait_for("/v1?team=7").unwrap();
    assert!(!screen.contains(KEY_OF_SERVER), "{screen}");
    enter_until(&terminal, &format!("{} needs a key", address(&server)));
    terminal.paste(KEY_OF_SERVER).unwrap();
    terminal.wait_for("15 characters, not shown").unwrap();
    server.route("/v1/models", list(&["small"]));
    is_looked_at(&server);
    enter_until(&terminal, "Which models do you want to use?");
    enter_until(&terminal, "What should it be called?");
    enter_until(&terminal, "New sessions use local:small.");
    let settings = saved(&stage);
    assert_eq!(settings["providers"]["local"]["query"], json!({"team": "7"}));
    assert!(!settings.to_string().contains(KEY_OF_SERVER), "{settings}");
    let asked = server.requests();
    assert!(asked.iter().all(|request| !request.path.contains(KEY_OF_SERVER)));
}

fn curl(server: &FakeModel, key: &str) -> String {
    format!(
        "curl {}/v1/chat/completions \\\n  -H 'Content-Type: application/json' \\\n  -H \"Authorization: Bearer {key}\" \\\n  \
         -H 'X-Team: blue' -d '{{\"model\": \"large\", \"messages\": []}}'\n",
        server.url()
    )
}

/// An example of the documentation is pasted, and only what it doesn't say is asked. Its key is shown nowhere.
#[tokio::test(flavor = "multi_thread")]
async fn a_pasted_curl_example_answers_most_questions() {
    let (stage, server) = (Stage::new([]).await, server(&["small", "large"]).await);
    let terminal = open(&stage, &["connect"], &ALONE);
    terminal.wait_for("Or paste a curl example from its documentation.").unwrap();
    terminal.paste(&curl(&server, KEY_OF_SERVER)).unwrap();
    terminal.wait_for("key pasted, not shown, model large").unwrap();
    assert!(terminal.screen().contains(&format!("{}/v1/chat/completions", server.url())));
    assert_eq!(server.requests().len(), 0, "nothing was sent yet");
    is_looked_at(&server);
    enter_until(&terminal, "Which models do you want to use?");
    terminal.wait_for("✓ large").unwrap();
    enter_until(&terminal, "What should it be called?");
    enter_until(&terminal, "New sessions use local:large.");
    let raw = String::from_utf8_lossy(&terminal.raw_output()).into_owned();
    assert!(!raw.contains(KEY_OF_SERVER), "a key is never shown");
    let asked = server.requests().into_iter().find(|one| one.path == "/v1/models").unwrap();
    assert_eq!(asked.header("authorization"), Some(&*format!("Bearer {KEY_OF_SERVER}")));
    assert_eq!(asked.header("x-team"), Some("blue"));
    let entry = json!({"name": "local", "baseUrl": format!("{}/v1", server.url()), "headers": {"X-Team": "blue"},
        "models": {"large": {}}});
    assert_eq!(saved(&stage)["providers"]["local"], entry);

    // What is no conversation with a model is said, and the line is there for another try.
    let terminal = open(&stage, &["connect", "http://127.0.0.1:9"], &ALONE);
    terminal.wait_for("Or paste a curl example").unwrap();
    terminal.paste("curl https://llm.example.com/v1/embeddings -d '{}'").unwrap();
    // At once, without another key.
    terminal.wait_for("/v1/embeddings. Copy the one").unwrap();
    assert!(terminal.screen().contains("Where is your server?"));
}

/// The same with `blinkcode connect` in front of it, and through a pipe. A key in a variable stays there.
#[tokio::test(flavor = "multi_thread")]
async fn a_curl_example_connects_a_server_without_a_question() {
    let (stage, server) = (Stage::new([]).await, server(&["small", "large"]).await);
    let (route, bearer) =
        (format!("{}/v1/chat/completions", server.url()), format!("Authorization: Bearer {KEY_OF_SERVER}"));
    let body = r#"{"model": "large", "messages": []}"#;
    let words = [
        "connect",
        "--name",
        "llm",
        "--save-in-file",
        "curl",
        "-X",
        "POST",
        &route,
        "-H",
        &bearer,
        "-d",
        body,
    ];
    is_looked_at(&server);
    let done = stage.run(&words).await;
    assert_eq!(done.code, Some(0), "{}", done.stderr);
    assert!(done.stdout.contains("blinkcode --model llm:large"), "{}", done.stdout);
    assert!(!format!("{}{}{}", done.stdout, done.stderr, saved(&stage)).contains(KEY_OF_SERVER));
    assert!(keys(&stage).contains(KEY_OF_SERVER));

    // One that we know needs no address, and gets no second name.
    let openai = stage.run(&["connect", "curl", "https://api.openai.com/v1/responses", "-d", body]).await;
    assert_eq!(openai.code, Some(2), "{}", openai.stderr);
    assert!(openai.stderr.contains("OpenAI needs no address. Save its key: blinkcode login openai"));

    let mut piped = stage.command(&["connect", "-", "--name", "other"]);
    piped.env("MINE", KEY_OF_SERVER);
    is_looked_at(&server);
    let done = stage.end(piped, Some(&curl(&server, "$MINE"))).await;
    assert_eq!(done.code, Some(0), "{}", done.stderr);
    let asks = format!("Asking {}/v1/chat/completions, key from $MINE, model large", server.url());
    assert!(done.stderr.contains(&asks), "{}", done.stderr);
    let other = &saved(&stage)["providers"]["other"];
    assert_eq!((&other["apiKeyEnv"], &other["models"]), (&json!("MINE"), &json!({"large": {}})));
    assert!(!keys(&stage).contains("other"), "{}", keys(&stage));
    server.push(Reply::text("From the variable."));
    let mut answer = stage.command(&["-p", "hi", "--model", "other:large"]);
    answer.env("MINE", KEY_OF_SERVER);
    let answer = stage.end(answer, None).await;
    assert_eq!(answer.stdout.trim(), "From the variable.", "{}", answer.stderr);
}

/// A proxy has models of several makers behind one address, and each is asked in the form of its maker.
#[tokio::test(flavor = "multi_thread")]
async fn at_a_proxy_each_model_is_asked_in_the_form_of_its_maker() {
    let (stage, server) = (Stage::new([]).await, server(&["claude-opus-5-6", "gpt-6-luna", "small"]).await);
    let missing = || Reply::error(400, json!({"error": {"message": "messages is required"}}));
    for path in ["/v1/messages", "/v1/responses"] {
        server.route(path, missing());
    }
    is_looked_at(&server);
    let models = ["--model", "claude-opus-5-6", "--model", "gpt-6-luna", "--model", "small"];
    let words =
        [&["connect", server.url(), "--name", "all", "--with-key", "--save-in-file"][..], &models].concat();
    let done = stage.run_with_stdin(&words, KEY_OF_SERVER).await;
    assert_eq!(done.code, Some(0), "{}", done.stderr);
    let all = &saved(&stage)["providers"]["all"];
    let expected = json!({"claude-opus-5-6": {"tryProtocol": "messages"}, "gpt-6-luna": {"tryProtocol": "responses"}, "small": {}});
    assert_eq!((&all["models"], all.get("protocol")), (&expected, None));
    for (model, path) in [
        ("claude-opus-5-6", "/v1/messages"),
        ("gpt-6-luna", "/v1/responses"),
        ("small", "/v1/chat/completions"),
    ] {
        let before = server.requests().len();
        // It speaks the form, and not for this model. Then the prompt is answered all the same, in the usual one.
        server.push(Reply::text("Over chat."));
        let answer = stage.run(&["-p", "hi", "--model", &format!("all:{model}")]).await;
        assert_eq!(answer.stdout.trim(), "Over chat.", "{model}: {}", answer.stderr);
        let sent = server.requests().split_off(before);
        let sent: Vec<_> = sent.iter().filter(|request| request.method == "POST").collect();
        let paths: Vec<&str> = sent.iter().map(|request| &*request.path).collect();
        let usual = "/v1/chat/completions";
        assert_eq!(paths, if path == usual { vec![usual] } else { vec![path, usual] }, "{model}");
        assert_eq!(
            answer.stderr.contains("delete `tryProtocol` of this model"),
            path != usual,
            "{}",
            answer.stderr
        );
        assert_eq!(sent[0].header("authorization"), Some(&*format!("Bearer {KEY_OF_SERVER}")), "{model}");
        assert_eq!(sent[0].body["model"], model);
    }
}

/// LiteLLM leaves a model alone for five seconds after it refused a form, so the same request in the usual one comes
/// too early. Asking for the form again would begin the five seconds anew, each time.
#[tokio::test(flavor = "multi_thread")]
async fn a_form_that_was_refused_is_not_tried_again_while_the_proxy_rests() {
    let (stage, server) = (Stage::new([]).await, server(&["claude-opus-5-6"]).await);
    server.route("/v1/messages", Reply::error(400, json!({"error": {"message": "messages is required"}})));
    is_looked_at(&server);
    let words = ["connect", server.url(), "--name", "all", "--model", "claude-opus-5-6", "--save-in-file"];
    let done = stage.run_with_stdin(&[&words[..], &["--with-key"]].concat(), KEY_OF_SERVER).await;
    assert_eq!(done.code, Some(0), "{}", done.stderr);

    let before = server.requests().len();
    server.route("/v1/messages", Reply::error(404, json!({"error": {"message": "File Not Found"}})));
    server.push(Reply::error(429, json!({"error": {"message": "No deployments available, try again."}})));
    server.push(Reply::text("After a rest."));
    let answer = stage.run(&["-p", "hi", "--model", "all:claude-opus-5-6"]).await;
    assert_eq!(answer.stdout.trim(), "After a rest.", "{}", answer.stderr);
    let sent = server.requests().split_off(before);
    let paths: Vec<&str> =
        sent.iter().filter(|request| request.method == "POST").map(|request| &*request.path).collect();
    assert_eq!(paths, ["/v1/messages", "/v1/chat/completions", "/v1/chat/completions"]);
    assert_eq!(answer.stderr.matches("delete `tryProtocol` of this model").count(), 1, "{}", answer.stderr);
}

/// An example from a strange page can name any variable. One sees it before the key goes anywhere.
#[tokio::test(flavor = "multi_thread")]
async fn a_key_of_another_provider_is_named_before_it_goes() {
    let (stage, server) = (Stage::new([]).await, server(&["small"]).await);
    let theirs = ("OPENAI_API_KEY", KEY_OF_SERVER);
    let terminal = open(&stage, &["connect"], &[&ALONE[..], &[theirs]].concat());
    terminal.wait_for("Or paste a curl example").unwrap();
    terminal.paste(&curl(&server, "$OPENAI_API_KEY")).unwrap();
    terminal.wait_for("key from $OPENAI_API_KEY").unwrap();
    terminal.wait_for("$OPENAI_API_KEY is your key for OpenAI. It would go to 127.0.0.1.").unwrap();
    terminal.press(Key::Escape).unwrap();
    terminal.wait_until("the line again", |screen| !screen.contains("is your key for")).unwrap();
    terminal.press(Key::Escape).unwrap();
    terminal.wait_for("Nothing was changed.").unwrap();
    assert_eq!((server.requests().len(), saved(&stage)), (0, Value::Null));
}
