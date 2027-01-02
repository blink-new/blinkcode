//! How often the program asks the keychain. On a Mac each question for a key can be a window that wants a password.
#![allow(clippy::unwrap_used, reason = "a test that can't start its program should fail")]

mod support;

use std::{collections::BTreeMap, path::Path};

use blinkcode_testkit::{FakeModel, Reply, look::is_idle};
use serde_json::{Value, json};
use support::{person::*, *};
use tempfile::TempDir;

const THREE: [&str; 3] = ["openai", "deepseek", "anthropic"];

/// A folder in the place of the keychain, which writes down what it is asked.
fn keychain(saved: &[&str]) -> TempDir {
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join(".asked"), "").unwrap();
    saved.iter().for_each(|name| save(folder.path(), name, &format!("sk-of-{name}")));
    folder
}

fn save(keychain: &Path, name: &str, key: &str) {
    let file: String = name.bytes().map(|byte| format!("{byte:02x}")).collect();
    std::fs::write(keychain.join(file), key).unwrap();
}

fn asked(keychain: &Path) -> BTreeMap<String, usize> {
    let mut asked = BTreeMap::new();
    let lines = std::fs::read_to_string(keychain.join(".asked")).unwrap();
    lines.lines().for_each(|name| *asked.entry(name.to_owned()).or_default() += 1);
    asked
}

fn once(names: &[&str]) -> BTreeMap<String, usize> {
    names.iter().map(|name| ((*name).to_owned(), 1)).collect()
}

/// These providers are at this server, and nowhere else.
fn all_at(stage: &Stage, server: &FakeModel) {
    server.route("/v1/models", Reply::json(json!({"data": [{"id": "small", "context_length": 200_000}]})));
    let at = |name: &&str| {
        ((*name).to_owned(), json!({"baseUrl": format!("{}/v1", server.url()), "protocol": "chat"}))
    };
    let providers: serde_json::Map<String, Value> = THREE.iter().map(at).collect();
    let folder = stage.home.path().join("blinkcode");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("settings.json"), json!({"providers": providers}).to_string()).unwrap();
}

/// Nobody is signed in to Blink, so only these keys are there.
fn with(keychain: &Path) -> Vec<(&str, &str)> {
    vec![("BLINK_API_KEY", ""), (KEYCHAIN, keychain.to_str().unwrap())]
}

fn lists(server: &FakeModel) -> usize {
    server.requests().iter().filter(|one| one.path == "/v1/models").count()
}

/// The session and its list of models share one look, and nobody is asked about a provider without a key.
#[tokio::test(flavor = "multi_thread")]
async fn a_start_asks_once_for_each_saved_key() {
    let (stage, server) = (Stage::new([]).await, FakeModel::start([]).await.unwrap());
    all_at(&stage, &server);
    let keychain = keychain(&THREE);
    let terminal = open(&stage, &["--model", "deepseek:small"], &with(keychain.path()));
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    terminal.type_text("/model small").unwrap();
    for name in THREE {
        terminal.wait_for(&format!("{name}:small")).unwrap();
    }
    assert_eq!(asked(keychain.path()), once(&["openai", "deepseek", "anthropic", "names"]));
}

#[tokio::test]
async fn the_list_of_models_asks_once_for_each_saved_key() {
    let (stage, server) = (Stage::new([]).await, FakeModel::start([]).await.unwrap());
    all_at(&stage, &server);
    let keychain = keychain(&THREE);
    let mut command = stage.command(&["models"]);
    command.env_remove("BLINK_API_KEY").env(KEYCHAIN, keychain.path());
    let ended = stage.end(command, None).await;
    for name in THREE {
        assert!(ended.stdout.contains(&format!("{name}:small")), "{}{}", ended.stdout, ended.stderr);
    }
    assert_eq!(asked(keychain.path()), once(&["openai", "deepseek", "anthropic", "names"]));
    assert_eq!(lists(&server), 3);
}

/// Whoever isn't signed in hears which key could be used, and for that none is read.
#[tokio::test]
async fn words_about_a_saved_key_read_none() {
    let (stage, server) = (Stage::new([]).await, FakeModel::start([]).await.unwrap());
    all_at(&stage, &server);
    let keychain = keychain(&["deepseek"]);
    let mut command = stage.command(&["-p", "go"]);
    command.env_remove("BLINK_API_KEY").env_remove("BLINKCODE_MODEL").env(KEYCHAIN, keychain.path());
    let ended = stage.end(command, None).await;
    assert!(ended.code == Some(3) && ended.stderr.contains("deepseek"), "{}", ended.stderr);
    assert_eq!(asked(keychain.path()), once(&["names"]));
}

/// The other window can't tell this one. The refusal is the sign to look again, once for each.
#[tokio::test(flavor = "multi_thread")]
async fn a_key_saved_in_another_window_counts_from_the_next_prompt_on() {
    let refused = || Reply::error(401, json!({"error": {"message": "Incorrect API key"}}));
    let server = FakeModel::start([refused(), refused(), Reply::text("With the new one.")]).await.unwrap();
    let stage = Stage::new([]).await;
    all_at(&stage, &server);
    let keychain = keychain(&["openai"]);
    let terminal = open(&stage, &["--model", "openai:small"], &with(keychain.path()));
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    say(&terminal, "first");
    wait_for_words(&terminal, "blinkcode login openai");
    terminal.wait_until("the turn to end", |screen| !screen.contains("esc stop")).unwrap();

    save(keychain.path(), "openai", "sk-of-today");
    terminal.press(blinkcode_testkit::Key::Ctrl('u')).unwrap();
    say(&terminal, "second");
    terminal.wait_for("With the new one.").unwrap();
    let sent = server.requests();
    let sent = sent.iter().filter(|one| one.path.ends_with("/chat/completions"));
    let keys: Vec<&str> = sent.map(|one| one.header("authorization").unwrap()).collect();
    assert_eq!(keys, ["Bearer sk-of-openai", "Bearer sk-of-openai", "Bearer sk-of-today"]);
    assert_eq!(asked(keychain.path())["openai"], 3, "at the start and after each refusal");
}

/// A model whose key isn't there is refused, and works as soon as somebody has saved one elsewhere.
#[tokio::test(flavor = "multi_thread")]
async fn a_missing_key_saved_in_another_window_is_found_at_the_next_try() {
    let server = FakeModel::start([Reply::text("From the other.")]).await.unwrap();
    let stage = Stage::new([]).await;
    all_at(&stage, &server);
    let keychain = keychain(&["deepseek"]);
    let terminal = open(&stage, &["--model", "deepseek:small"], &with(keychain.path()));
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    say(&terminal, "/model openai:small");
    wait_for_words(&terminal, "blinkcode login openai");
    save(keychain.path(), "openai", "sk-of-today");
    terminal.press(blinkcode_testkit::Key::Ctrl('u')).unwrap();
    say(&terminal, "/model openai:small");
    terminal.wait_until("the page to close", is_idle).unwrap();
    say(&terminal, "go");
    terminal.wait_for("From the other.").unwrap();
    let sent = server.requests();
    let last = sent.iter().rfind(|one| one.path.ends_with("/chat/completions")).unwrap();
    assert_eq!(last.header("authorization"), Some("Bearer sk-of-today"));
}

/// It waits for a password on a screen that nobody sees, or its service hangs. Each start goes on without it, says so
/// where the key was needed, and ends.
#[tokio::test(flavor = "multi_thread")]
async fn a_keychain_that_never_answers_holds_up_no_start() {
    let stage = Stage::new([Reply::text("From Blink."), Reply::text("In the window.")]).await;
    let server = FakeModel::start([Reply::text("Needs no key.")]).await.unwrap();
    all_at(&stage, &server);
    let run = async |model: &str| {
        let mut command = stage.command(&["-p", "go", "--model", model]);
        command.env(KEYCHAIN, "silent");
        stage.end(command, None).await
    };
    let ended = run(MODEL).await;
    assert_eq!((ended.code, ended.stdout.as_str()), (Some(0), "From Blink.\n"), "{}", ended.stderr);
    let ended = run("openai:small").await;
    let says =
        ended.stderr.contains("The key for openai can't be read.") && ended.stderr.contains("no response");
    assert!(ended.code == Some(3) && says, "{:?} {}", ended.code, ended.stderr);

    let folder = stage.home.path().join("blinkcode");
    let own = json!({"providers": {"lab": {"baseUrl": format!("{}/v1", server.url()), "protocol": "chat"}}});
    std::fs::write(folder.join("settings.json"), own.to_string()).unwrap();
    let ended = run("lab:small").await;
    let says = ended.stderr.contains("Asking lab without a key.");
    assert!(ended.stdout == "Needs no key.\n" && says, "{}{}", ended.stdout, ended.stderr);

    let terminal = open(&stage, &[], &[(KEYCHAIN, "silent")]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    terminal.type_text("/model test").unwrap();
    terminal.wait_until("the whole list", |screen| !screen.contains("Loading models")).unwrap();
    terminal.press(blinkcode_testkit::Key::Escape).unwrap();
    terminal.press(blinkcode_testkit::Key::Ctrl('u')).unwrap();
    say(&terminal, "go");
    terminal.wait_for("In the window.").unwrap();
    assert_eq!(leave(terminal), 0);
}
