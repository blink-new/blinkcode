//! `/connect`: a person at a real terminal adds a provider, with keys only and with clicks only.

#![allow(clippy::unwrap_used, reason = "a test that can't start its program should fail")]

mod support;

use blinkcode_testkit::{FakeModel, Key, Reply, Terminal};
use serde_json::{Value, json};
use support::{person::*, *};

const SECRET: &str = "sk-the-real-one-4711";

/// A server that speaks Chat Completions and lists two models.
async fn provider() -> FakeModel {
    let server = FakeModel::start([]).await.unwrap();
    let models = json!({"object": "list", "data": [{"id": "org/coder"}, {"id": "org/small"}]});
    server.route("/v1/models", Reply::json(models));
    let missing = || Reply::error(404, json!({"error": {"message": "not found"}}));
    for route in ["/v1/responses", "/v1/messages", "/anthropic/v1/messages"] {
        server.route(route, missing());
    }
    server
        .route("/v1/chat/completions", Reply::error(400, json!({"error": {"message": "model is required"}})));
    server
}

/// Nothing of another provider is on this computer, and no server answers at a usual port.
const ALONE: [(&str, &str); 1] = [("OLLAMA_HOST", "127.0.0.1:1")];

fn settings(stage: &Stage) -> String {
    std::fs::read_to_string(stage.home.path().join("blinkcode/settings.json")).unwrap_or_default()
}

fn ready(terminal: &Terminal) {
    terminal.wait_for("Ask for anything").unwrap();
}

/// F-0693: from the prompt to the first answer of another provider, without opening a file or
/// starting anything again. The words go to that provider and not to Blink.
#[tokio::test(flavor = "multi_thread")]
async fn the_session_goes_on_with_the_chosen_model() {
    let (stage, server) = (Stage::new([]).await, provider().await);
    let more = [ALONE[0], ("ACME", SECRET)];
    let terminal = open(&stage, &[], &more);
    ready(&terminal);
    say(&terminal, "/connect");
    terminal.wait_for("All others").unwrap();
    let example =
        format!("curl {}/v1/chat/completions -H \"Authorization: Bearer $ACME\" -d '{{}}'", server.url());
    terminal.paste(&example).unwrap();
    terminal.wait_for("Which model").unwrap();
    server.route("/v1/chat/completions", Reply::text("Here I am."));
    terminal.press(Key::Enter).unwrap();
    ready(&terminal);
    let before = stage.asked().len();
    say(&terminal, "are you there");
    terminal.wait_for("Here I am.").unwrap();
    assert_eq!(stage.asked().len(), before, "nothing of it goes to Blink");
    let requests = server.requests();
    let sent = requests.iter().rfind(|request| request.path.ends_with("/chat/completions")).unwrap();
    assert_eq!(sent.body["model"], "org/coder");
    assert_eq!(sent.header("authorization"), Some(format!("Bearer {SECRET}").as_str()));
    assert_eq!(leave(terminal), 0);
}

/// An address that is typed where the list is, and nothing else: it is asked, corrected and saved.
#[tokio::test(flavor = "multi_thread")]
async fn an_address_is_typed_into_the_list_and_connected() {
    let (stage, server) = (Stage::new([]).await, provider().await);
    let terminal = open(&stage, &[], &ALONE);
    ready(&terminal);
    say(&terminal, "/connect");
    terminal.wait_for("Connect a provider").unwrap();
    terminal.wait_for("All others").unwrap();
    // Blink stands first, and is chosen already.
    let screen = terminal.screen();
    assert!(screen.find("Blink").unwrap() < screen.find("Anthropic").unwrap(), "{screen}");
    let host = server.url().trim_start_matches("http://");
    terminal.type_text(host).unwrap();
    terminal.wait_for("This address").unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("Which model should this session go on with?").unwrap();
    terminal.wait_for("org/small").unwrap();
    let kept: Value = serde_json::from_str(&settings(&stage)).unwrap();
    let entry = kept["providers"].as_object().unwrap().values().next().unwrap().clone();
    assert_eq!(entry, json!({"baseUrl": format!("{}/v1", server.url()), "protocol": "chat"}));
    terminal.press(Key::Escape).unwrap();
    ready(&terminal);
    assert_eq!(leave(terminal), 0);
}

/// A pasted example has a key in it. It is never on the screen, in the settings or in the prompts
/// that are kept, also when the address turns out to be wrong.
#[tokio::test(flavor = "multi_thread")]
async fn a_pasted_example_never_shows_its_key() {
    let (stage, server) = (Stage::new([]).await, provider().await);
    let terminal = open(&stage, &[], &ALONE);
    ready(&terminal);
    say(&terminal, "/connect");
    terminal.wait_for("All others").unwrap();
    let example = |place: &str| {
        format!(
            "curl {place}/v1/chat/completions \\\n  -H \"Authorization: Bearer {SECRET}\" \\\n  -d '{{\"model\": \"org/coder\"}}'"
        )
    };
    terminal.paste(&example("http://127.0.0.1:1")).unwrap();
    terminal.wait_for("Nothing answers").unwrap();
    terminal.press(Key::Escape).unwrap();
    terminal.wait_for("All others").unwrap();
    assert_eq!(settings(&stage), "", "what didn't answer is not saved");
    terminal.paste(&example(server.url())).unwrap();
    // This computer has no keychain, or it has one and says nothing.
    terminal
        .wait_until("the end of the look", |screen| {
            screen.contains("Which model") || screen.contains("Keep the key in a file")
        })
        .unwrap();
    if terminal.screen().contains("Keep the key in a file") {
        terminal.press(Key::Enter).unwrap();
        terminal.wait_for("Which model").unwrap();
    }
    terminal.press(Key::Escape).unwrap();
    ready(&terminal);
    let shown = String::from_utf8_lossy(&terminal.raw_output()).into_owned();
    assert!(!shown.contains(SECRET) && !settings(&stage).contains(SECRET));
    assert_eq!(leave(terminal), 0);
    let kept = std::fs::read_to_string(stage.home.path().join("blinkcode/data/history.jsonl"));
    assert!(!kept.unwrap_or_default().contains(SECRET));
}

/// F-0695: a key in a variable is offered with its place, is used from there, and is never shown. By
/// mouse alone.
#[tokio::test(flavor = "multi_thread")]
async fn what_is_on_the_computer_is_offered_and_taken_with_clicks() {
    let (stage, server) = (Stage::new([]).await, provider().await);
    let folder = stage.home.path().join(".config/opencode");
    std::fs::create_dir_all(&folder).unwrap();
    let theirs = json!({"providers": {"tools": {"name": "Tools", "env": ["TOOLS"],
        "package": "@opencode/ai/providers/openai-compatible",
        "settings": {"baseURL": format!("{}/v1", server.url())}}}});
    std::fs::write(folder.join("opencode.json"), theirs.to_string()).unwrap();
    let more = [("OLLAMA_HOST", "127.0.0.1:1"), ("TOOLS", SECRET), ("OPENROUTER_API_KEY", "sk-hidden")];
    let terminal = open(&stage, &[], &more);
    ready(&terminal);
    say(&terminal, "/connect");
    terminal.wait_for("Found on this computer").unwrap();
    let screen = terminal.screen();
    assert!(screen.contains("key in OPENROUTER_API_KEY"), "{screen}");
    assert!(screen.contains("in the settings of OpenCode"), "{screen}");
    assert!(server.requests().is_empty() && settings(&stage).is_empty(), "nothing happens before a yes");
    click(&terminal, "Tools");
    terminal.wait_for("Which model").unwrap();
    assert!(settings(&stage).contains("\"apiKeyEnv\": \"TOOLS\""), "{}", settings(&stage));
    assert_eq!(server.requests()[0].header("authorization"), Some(format!("Bearer {SECRET}").as_str()));
    click(&terminal, "Take it out");
    terminal.wait_for("Took tools out of your settings").unwrap();
    assert!(!settings(&stage).contains("tools"), "{}", settings(&stage));
    let shown = String::from_utf8_lossy(&terminal.raw_output()).into_owned();
    assert!(!shown.contains(SECRET) && !shown.contains("sk-hidden"));
    assert_eq!(leave(terminal), 0);
}

/// A wrong key is refused before it is saved, and the next one is asked for in the same place.
#[tokio::test(flavor = "multi_thread")]
async fn a_wrong_key_is_not_saved_and_can_be_typed_again() {
    let (stage, server) = (Stage::new([]).await, provider().await);
    let refusal = Reply::error(401, json!({"error": {"message": "no such key"}}));
    server.route("/v1/models", refusal);
    let terminal = open(&stage, &[], &ALONE);
    ready(&terminal);
    say(&terminal, &format!("/connect {}/v1", server.url()));
    terminal.wait_for("It wants a key").unwrap();
    terminal.paste("sk-wrong").unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("doesn't take this key").unwrap();
    assert_eq!(settings(&stage), "");
    // Back to the list, and out, with nothing left behind.
    terminal.press(Key::Escape).unwrap();
    terminal.wait_for("All others").unwrap();
    terminal.press(Key::Escape).unwrap();
    ready(&terminal);
    assert_eq!(leave(terminal), 0);
    assert_eq!(settings(&stage), "");
    assert!(!stage.home.path().join("blinkcode/data/provider-keys.json").exists());
}

/// Whoever leaves while an address is asked has changed nothing, also when it answers after that.
#[tokio::test(flavor = "multi_thread")]
async fn leaving_during_the_look_saves_nothing() {
    let (stage, server) = (Stage::new([]).await, provider().await);
    let gate = std::sync::Arc::new(tokio::sync::Barrier::new(2));
    let models = json!({"object": "list", "data": [{"id": "org/coder"}]});
    server.route("/v1/models", Reply::json(models).waits_at(&gate));
    let terminal = open(&stage, &[], &ALONE);
    ready(&terminal);
    say(&terminal, &format!("/connect {}/v1", server.url()));
    terminal.wait_for("Looking").unwrap();
    terminal.press(Key::Escape).unwrap();
    ready(&terminal);
    gate.wait().await;
    // The list opens on another visit, and waits for nothing of the last one.
    say(&terminal, "/connect");
    terminal.wait_for("All others").unwrap();
    assert_eq!(settings(&stage), "");
    terminal.press(Key::Escape).unwrap();
    ready(&terminal);
    assert_eq!(leave(terminal), 0);
    assert_eq!(settings(&stage), "");
}

/// In a window of 80 by 24, and in one of 40 columns, every page can be read and used.
#[tokio::test(flavor = "multi_thread")]
async fn it_works_in_a_small_window() {
    for cols in [80, 40] {
        let (stage, server) = (Stage::new([]).await, provider().await);
        let terminal = open(&stage, &[], &ALONE);
        ready(&terminal);
        terminal.resize(24, cols).unwrap();
        terminal.type_text("/connect").unwrap();
        terminal.wait_for("/connect").unwrap();
        terminal.press(Key::Enter).unwrap();
        terminal.wait_for("Connect a provider").unwrap();
        terminal.wait_for("Anthropic").unwrap();
        terminal.paste(&format!("{}/v1", server.url())).unwrap();
        terminal.wait_for("org/coder").unwrap();
        let screen = terminal.screen();
        assert!(screen.lines().all(|line| line.chars().count() <= usize::from(cols)), "{screen}");
        terminal.press(Key::Escape).unwrap();
        assert_eq!(leave(terminal), 0);
    }
}
