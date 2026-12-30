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

/// Every file of the home and the project with this text in it.
fn holding(stage: &Stage, text: &str) -> Vec<String> {
    fn look(folder: &std::path::Path, text: &[u8], found: &mut Vec<String>) {
        for path in std::fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().path()) {
            if path.is_dir() {
                look(&path, text, found);
            } else if std::fs::read(&path).unwrap().windows(text.len()).any(|part| part == text) {
                found.push(path.file_name().unwrap().to_string_lossy().into_owned());
            }
        }
    }
    let mut found = Vec::new();
    look(stage.home.path(), text.as_bytes(), &mut found);
    look(stage.project.path(), text.as_bytes(), &mut found);
    found
}

fn example(place: &str) -> String {
    format!(
        "curl {place}/v1/chat/completions \\\n  -H \"Authorization: Bearer {SECRET}\" \\\n  -d '{{\"model\": \"org/coder\"}}'"
    )
}

/// The look has ended well. True when the person is asked first where the key may go, because this
/// computer has no keychain.
fn asks_for_a_file(terminal: &Terminal) -> bool {
    let is_over = |screen: &str| screen.contains("Which model") || screen.contains("Keep the key in a file");
    terminal.wait_until("the end of the look", is_over).unwrap();
    terminal.screen().contains("Keep the key in a file")
}

/// A pasted example has a key in it, and that is nowhere but in the key's own place: not on the
/// screen, in the settings, the prompts that are kept, the session, the log, a report, or what the line gives
/// back with undo. Also when the address doesn't answer.
#[tokio::test(flavor = "multi_thread")]
async fn a_pasted_example_leaves_its_key_nowhere_else() {
    let (stage, server) = (Stage::new([Reply::text("Hello.")]).await, provider().await);
    let terminal = open(&stage, &["--debug"], &ALONE);
    ready(&terminal);
    say(&terminal, "/connect");
    terminal.wait_for("All others").unwrap();
    terminal.paste(&example("http://127.0.0.1:1")).unwrap();
    terminal.wait_for("Nothing answers").unwrap();
    assert_eq!(holding(&stage, SECRET), Vec::<String>::new(), "what didn't answer is not saved");
    terminal.press(Key::Escape).unwrap();
    terminal.wait_for("All others").unwrap();
    terminal.paste(&example(server.url())).unwrap();
    let in_file = asks_for_a_file(&terminal);
    if in_file {
        terminal.press(Key::Enter).unwrap();
        terminal.wait_for("Which model").unwrap();
    }
    terminal.press(Key::Escape).unwrap();
    ready(&terminal);
    // What the prompt gives back: the last steps, and the prompts from before.
    for key in [Key::Ctrl('_'), Key::Ctrl('_'), Key::Up, Key::Up, Key::Ctrl('u')] {
        terminal.press(key).unwrap();
    }
    ready(&terminal);
    say(&terminal, "hello");
    terminal.wait_for("Hello.").unwrap();
    // An error, so that the report has something to say about this session.
    stage.model.push(Reply::error(400, json!({"error": {"message": "a strange request"}})));
    say(&terminal, "once more");
    terminal.wait_for("a strange request").unwrap();
    let shown = String::from_utf8_lossy(&terminal.raw_output()).into_owned();
    assert_eq!(leave(terminal), 0);

    assert!(!shown.contains(SECRET));
    let report = stage.run(&["report", "--save", "report.txt"]).await;
    assert_eq!(report.code, Some(0), "{}", report.stderr);
    assert!(stage.read("report.txt").contains("a strange request"), "{}", stage.read("report.txt"));
    let own: &[&str] = if in_file { &["provider-keys.json"] } else { &[] };
    assert_eq!(holding(&stage, SECRET), own);
    // The search finds what is there: the prompt is in the session and among the kept ones.
    assert!(holding(&stage, "hello").len() >= 2, "{:?}", holding(&stage, "hello"));
    let kept: Value = serde_json::from_str(&settings(&stage)).unwrap();
    let name = kept["providers"].as_object().unwrap().keys().next().unwrap().clone();
    assert_eq!(stage.run(&["connect", "--remove", &name]).await.code, Some(0));
    assert_eq!(holding(&stage, SECRET), Vec::<String>::new());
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

/// Whoever leaves in the middle leaves nothing behind, neither half a provider nor a key without
/// one: with Esc and with the whole program while the address is asked, also when it answers after
/// that, and at the question where the key may go.
#[tokio::test(flavor = "multi_thread")]
async fn leaving_in_the_middle_leaves_nothing_behind() {
    for way in ["esc", "the program", "the question"] {
        let (stage, server) = (Stage::new([]).await, provider().await);
        let gate = std::sync::Arc::new(tokio::sync::Barrier::new(2));
        if way != "the question" {
            let models = json!({"object": "list", "data": [{"id": "org/coder"}]});
            server.route("/v1/models", Reply::json(models).waits_at(&gate));
        }
        let terminal = open(&stage, &[], &ALONE);
        ready(&terminal);
        say(&terminal, "/connect");
        terminal.wait_for("All others").unwrap();
        terminal.paste(&example(server.url())).unwrap();
        if way == "the question" {
            if !asks_for_a_file(&terminal) {
                // It is in the keychain of this computer already, and the provider is whole.
                let kept: Value = serde_json::from_str(&settings(&stage)).unwrap();
                let name = kept["providers"].as_object().unwrap().keys().next().unwrap().clone();
                assert_eq!(leave(terminal), 0);
                assert_eq!(stage.run(&["connect", "--remove", &name]).await.code, Some(0));
                continue;
            }
        } else {
            terminal.wait_for("Looking").unwrap();
        }
        if way != "the program" {
            terminal.press(Key::Escape).unwrap();
            ready(&terminal);
        }
        if way == "esc" {
            gate.wait().await;
            // The list opens on another visit, and waits for nothing of the last one.
            say(&terminal, "/connect");
            terminal.wait_for("All others").unwrap();
            terminal.press(Key::Escape).unwrap();
            ready(&terminal);
        }
        assert_eq!(leave(terminal), 0, "{way}");
        if way == "the program" {
            gate.wait().await;
        }
        assert_eq!(settings(&stage), "", "{way}");
        assert_eq!(holding(&stage, SECRET), Vec::<String>::new(), "{way}");
    }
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

/// Waits for a sentence, also when it goes over several rows.
fn reads(terminal: &Terminal, words: &str) {
    let has = |screen: &str| screen.split_whitespace().collect::<Vec<_>>().join(" ").contains(words);
    terminal.wait_until(words, has).unwrap();
}

/// Blink answers with this plan, this balance and this price of one model.
fn blink(stage: &Stage, plan: &str, balance: f64, dollars: f64) {
    let route = |path: &str, body: Value| stage.model.route(path, Reply::json(body));
    route("/api/v1/ai/key", json!({"data": {"plan": plan, "is_free_tier": plan == "free"}}));
    route("/api/v1/ai/credits", json!({"data": {"remaining": balance, "plan_credits": 74.5}}));
    route("/api/usage/summary", json!({"balance": {"workspace": {"id": "wsp_1", "name": "Acme"}}}));
    let price = |unit: &str| json!({"unit": unit, "per": 1_000_000, "usd": dollars});
    let model = json!({"id": "maker/live-model", "type": "language", "context_window": 200_000,
        "supported_parameters": ["tools"], "prices": [price("input_token"), price("output_token")]});
    route("/api/v1/ai/models", json!({"data": [model]}));
}

fn open_blink(terminal: &Terminal) {
    say(terminal, "/connect");
    terminal.wait_for("All others").unwrap();
    terminal.press(Key::Enter).unwrap();
}

/// F-0698: the prices, the balance and the workspace on the page are those Blink says at this
/// moment, also after it changed them.
#[tokio::test(flavor = "multi_thread")]
async fn blinks_page_shows_what_blink_says_now() {
    let stage = Stage::new([]).await;
    blink(&stage, "pro", 21.8, 1.25);
    let terminal = open(&stage, &[], &ALONE);
    ready(&terminal);
    open_blink(&terminal);
    reads(&terminal, "Signed in to Acme. $21.80 and 74.5 plan credits are left.");
    terminal.wait_for("$1.25 in, $1.25 out").unwrap();
    terminal.press(Key::Escape).unwrap();
    ready(&terminal);
    blink(&stage, "pro", 3.5, 2.75);
    open_blink(&terminal);
    terminal.wait_for("$2.75 in, $2.75 out").unwrap();
    let screen = terminal.screen();
    assert!(screen.contains("$3.50") && !screen.contains("1.25") && !screen.contains("21.80"), "{screen}");
    terminal.press(Key::Escape).unwrap();
    ready(&terminal);
    assert_eq!(leave(terminal), 0);
}

/// When Blink can't be asked, the page says so, and no number from before stands there.
#[tokio::test(flavor = "multi_thread")]
async fn without_blink_there_is_no_old_number() {
    let stage = Stage::new([]).await;
    blink(&stage, "pro", 21.8, 1.25);
    let terminal = open(&stage, &[], &ALONE);
    ready(&terminal);
    open_blink(&terminal);
    terminal.wait_for("$1.25 in").unwrap();
    terminal.press(Key::Escape).unwrap();
    ready(&terminal);
    for path in ["ai/key", "ai/credits", "ai/models"] {
        let down = Reply::error(503, json!({"error": {"message": "down"}}));
        stage.model.route(&format!("/api/v1/{path}"), down);
    }
    open_blink(&terminal);
    reads(&terminal, "could not be asked, so none is shown");
    reads(&terminal, "The models and their prices could not be asked");
    let screen = terminal.screen();
    // The meter of the session at the end of the screen counts what this session spent.
    assert!(!screen.contains("1.25") && !screen.contains("21.80"), "{screen}");
    terminal.press(Key::Escape).unwrap();
    ready(&terminal);
    assert_eq!(leave(terminal), 0);
}

/// On the Free plan nobody picks a model that can't answer: the page says so first, and names what
/// works at once beside the plans.
#[tokio::test(flavor = "multi_thread")]
async fn on_the_free_plan_the_page_says_what_works() {
    let stage = Stage::new([]).await;
    blink(&stage, "free", 0.0, 1.25);
    let terminal = open(&stage, &[], &ALONE);
    ready(&terminal);
    open_blink(&terminal);
    reads(&terminal, "a Free account can't use Blink's models yet");
    let screen = terminal.screen();
    assert!(!screen.contains("live-model") && screen.contains("See the plans"), "{screen}");
    assert!(screen.find("Use a key of your own") < screen.find("See the plans"), "{screen}");
    // What is marked already works without paying anybody here.
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("All others").unwrap();
    terminal.press(Key::Escape).unwrap();
    ready(&terminal);
    assert_eq!(leave(terminal), 0);
}
