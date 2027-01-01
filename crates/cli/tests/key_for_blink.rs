//! `apiKeyHelper` at the top of the settings: a command that prints the key for Blink. `model_trouble.rs` is
//! about the one of another provider.

#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "a test that can't start its program should fail")]

mod support;

use std::path::PathBuf;

use blinkcode_testkit::{FakeModel, Key, Reply, Terminal, look::is_idle};
use serde_json::{Value, json};
use support::{person::*, *};

const PRINTED: &str = "blnk_ak_PRINTEDPRINTEDPRINTEDPRINT";

/// Somebody with a saved sign-in, which carries [`KEY`], and a command that prints other keys.
struct Person {
    stage: Stage,
}

impl Person {
    async fn new(replies: impl IntoIterator<Item = Reply>) -> Self {
        let stage = Stage::new(replies).await;
        let route = |path: &str, body: Value| stage.model.route(path, Reply::json(body));
        route("/api/v1/ai/key", json!({"data": {"plan": "pro", "is_free_tier": false}}));
        route("/api/v1/ai/credits", json!({"data": {"remaining": 21.8, "plan_credits": 74.5}}));
        route("/api/usage/summary", json!({"balance": {"workspace": {"id": "wsp_1", "name": "Acme"}}}));
        let person = Self { stage };
        let saved = format!("[default]\napi_key = \"{KEY}\"\nworkspace_id = \"wsp_1\"\n");
        person.put(".config/blink/config.toml", &saved);
        person
    }

    fn put(&self, name: &str, text: &str) {
        let path = self.stage.home.path().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn settings(&self, settings: &Value) {
        self.put("blinkcode/settings.json", &settings.to_string());
    }

    fn count(&self) -> PathBuf {
        self.stage.home.path().join("count")
    }

    /// Each run prints a key of its own, which ends with its number.
    fn line(&self) -> String {
        format!("echo x >> '{0}'; echo {PRINTED}$(wc -l < '{0}' | tr -d ' ')", self.count().display())
    }

    fn runs(&self) -> usize {
        std::fs::read_to_string(self.count()).unwrap_or_default().lines().count()
    }

    async fn run(&self, args: &[&str], more: &[(&str, &str)]) -> Ended {
        let mut command = self.stage.command(args);
        command.env_remove("BLINK_API_KEY").envs(more.iter().copied());
        self.stage.end(command, None).await
    }

    fn open(&self, args: &[&str], more: &[(&str, &str)]) -> Terminal {
        let usual =
            [("BLINK_API_KEY", ""), ("SSH_CONNECTION", "10.0.0.1 1 10.0.0.2 22"), ("BROWSER", "none")];
        open(&self.stage, args, &[&usual, more].concat())
    }

    fn keys(&self) -> Vec<String> {
        let requests = self.stage.model.requests();
        let asked = requests.iter().filter(|request| request.path.ends_with("/chat/completions"));
        asked.map(|request| request.header("authorization").unwrap().replace("Bearer ", "")).collect()
    }
}

fn printed(run: usize) -> String {
    format!("{PRINTED}{run}")
}

/// F-0009: the variable, then the command, then the saved sign-in. Each place is named, and the command runs
/// only when its key counts.
#[tokio::test]
async fn a_command_gives_the_key_for_blink() {
    let person = Person::new([Reply::text("one"), Reply::text("two")]).await;
    person.settings(&json!({"apiKeyHelper": person.line()}));
    let args = ["-p", "go", "--output-format", "stream-json"];
    let ended = person.run(&args, &[("BLINK_API_KEY", KEY)]).await;
    assert_eq!((ended.code, &ended.lines()[0]["key_source"]), (Some(0), &json!("BLINK_API_KEY")));
    assert_eq!(person.runs(), 0);

    let ended = person.run(&args, &[]).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    assert_eq!(ended.lines()[0]["key_source"], "apiKeyHelper");
    assert_eq!(person.keys(), [KEY.to_owned(), printed(1)]);
    assert_eq!(person.runs(), 1, "everything in one start shares a run");
    assert!(!(ended.stdout + &ended.stderr).contains(PRINTED));

    let status = person.run(&["auth", "status"], &[]).await;
    let words = "Using the key from apiKeyHelper. It overrides the different key from the saved sign-in";
    assert!(status.code == Some(0) && status.stdout.contains(words), "{}", status.stdout);
    for args in [&["usage"][..], &["doctor"]] {
        let before = person.runs();
        let ended = person.run(args, &[]).await;
        assert_eq!(person.runs(), before + 1, "{args:?}: {}{}", ended.stdout, ended.stderr);
    }
    let login = person.stage.run_with_stdin(&["login", "--with-key"], KEY).await;
    assert!(login.stderr.contains("wins over this sign-in"), "{}", login.stderr);
}

/// Without a key from the command nothing is sent: the saved sign-in may be of another workspace.
#[tokio::test]
async fn a_saved_sign_in_never_pays_for_a_command_that_fails() {
    for (line, why) in [
        ("exit 3", "the command exited with exit status: 3"),
        ("echo half-of; echo a-key", "the output must be a single word"),
        ("echo sk-ant-half-of", "a Blink key starts with blnk_ak_"),
        ("TOKEN=half-of sh key.sh", "these files are new or changed and need your approval: "),
    ] {
        let person = Person::new([]).await;
        person.stage.write("key.sh", &format!("echo {PRINTED}"));
        person.settings(&json!({"apiKeyHelper": line}));
        let ended = person.run(&["-p", "go"], &[]).await;
        assert_eq!(ended.code, Some(3), "{line}: {}", ended.stderr);
        assert!(person.keys().is_empty(), "{line}");
        let told = format!("`apiKeyHelper` returned no key: {why}");
        assert_eq!(ended.stderr.matches(&told).count(), 1, "{line}: {}", ended.stderr);
        let status = person.run(&["auth", "status"], &[]).await;
        assert!(status.code == Some(3) && status.stderr.contains(&told), "{line}: {}", status.stderr);
        assert!(!(ended.stdout + &ended.stderr + &status.stderr).contains("half-of"), "{line}");
    }
}

/// The command is asked again when the key is too old, and nobody gets to read one, not even in a refusal that
/// repeats it.
#[tokio::test]
async fn a_printed_key_for_blink_is_renewed_and_hidden() {
    let refuses = |key: String| {
        Reply::error(401, json!({"error": {"code": "invalid_api_key", "message": format!("No key {key}")}}))
    };
    let person = Person::new([]).await;
    for run in 1..9 {
        person.stage.model.push(refuses(printed(run)));
    }
    person.settings(&json!({"apiKeyHelper": person.line(), "apiKeyHelperTtlMs": 0}));
    let ended = person.run(&["-p", "go", "--debug", "--output-format", "stream-json"], &[]).await;
    assert_eq!(ended.code, Some(3), "{}", ended.stderr);
    let keys = person.keys();
    assert!(keys.len() == 2 && keys[0] != keys[1], "once more with a new one: {keys:?}");
    let said = ended.stdout + &ended.stderr;
    assert!(said.contains("No key blnk_ak_[hidden]") && !said.contains(PRINTED), "{said}");
    assert!(said.contains("The key comes from `apiKeyHelper` in your settings"), "{said}");
    let mut folders = vec![person.stage.home.path().join("blinkcode")];
    while let Some(folder) = folders.pop() {
        for path in std::fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().path()) {
            if path.is_dir() {
                folders.push(path);
            } else if !path.ends_with("settings.json") {
                let text = String::from_utf8_lossy(&std::fs::read(&path).unwrap()).into_owned();
                assert!(!text.contains(PRINTED), "{}", path.display());
            }
        }
    }
}

/// A search goes out with a key that counts at that moment, and not with the one of the last request.
#[tokio::test]
async fn a_search_asks_for_the_key_like_a_request() {
    let search = Reply::tool_calls(&[("s", "WebSearch", json!({"query": "herons"}))]);
    let person = Person::new([search, Reply::text("Done.")]).await;
    let hits = json!({"results": [{"title": "Herons", "url": "https://birds.example/", "description": "x"}]});
    person.stage.model.route("/api/v1/search", Reply::json(hits));
    person.settings(&json!({"apiKeyHelper": person.line(), "apiKeyHelperTtlMs": 0}));
    let ended = person.run(&["-p", "go", "--permission-mode", "bypass"], &[]).await;
    assert_eq!((ended.code, ended.stdout.trim()), (Some(0), "Done."), "{}", ended.stderr);
    let requests = person.stage.model.requests();
    let searched = requests.iter().find(|request| request.path == "/api/v1/search").unwrap();
    let key = searched.header("authorization").unwrap().replace("Bearer ", "");
    assert!(key.starts_with(PRINTED) && !person.keys().contains(&key), "{key} {:?}", person.keys());
}

/// A limit in dollars has to know who pays before the first call, and then nobody may have asked for the key yet: the
/// second start has the list of models on disk.
#[tokio::test]
async fn a_limit_asks_the_account_with_the_printed_key() {
    let person = Person::new([Reply::text("Done."), Reply::text("Done.")]).await;
    person.stage.has_models(&[(MODEL, 200_000)]);
    let left = json!({"data": {"remaining": 0, "plan_credits": 100}});
    person.stage.model.route("/api/v1/ai/credits", Reply::json(left));
    person.settings(&json!({"apiKeyHelper": person.line()}));
    for start in 1..=2 {
        let ended = person.run(&["-p", "go", "--max-budget-usd", "0.10"], &[]).await;
        assert_eq!(
            (ended.code, person.keys().last().unwrap()),
            (Some(0), &printed(start)),
            "{}",
            ended.stderr
        );
        let requests = person.stage.model.requests();
        let asked = requests.iter().filter(|request| request.path == "/api/v1/ai/credits");
        let keys: Vec<_> = asked.map(|request| request.header("authorization").unwrap()).collect();
        assert!(keys.len() == start && keys[start - 1].ends_with(&printed(start)), "{keys:?}");
        let sent = person.stage.asked()[start - 1]["max_tokens"].as_u64().unwrap();
        assert!(sent <= 6_000, "credits pay for no more: {sent}");
    }
}

/// After a sign-out the command isn't asked again: not for the next prompt, and not when the session comes back
/// to Blink from another provider.
#[tokio::test(flavor = "multi_thread")]
async fn a_sign_out_ends_the_command_for_the_session() {
    let person = Person::new([Reply::text("With a printed key.")]).await;
    person.stage.has_models(&[(MODEL, 200_000), ("zai/glm-5.4", 200_000)]);
    let here = FakeModel::start([]).await.unwrap();
    here.route("/v1/models", Reply::json(json!({"data": [{"id": "heron-9", "context_length": 200_000}]})));
    let own = json!({"here": {"baseUrl": format!("{}/v1", here.url())}});
    person.settings(&json!({"apiKeyHelper": person.line(), "apiKeyHelperTtlMs": 0, "providers": own}));
    let terminal = person.open(&["--model", "here:heron-9"], &[]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    say(&terminal, "/model blink:zai/glm-5.4");
    wait_for_model(&terminal, "glm-5.4");
    say(&terminal, "first");
    terminal.wait_for("With a printed key.").unwrap();
    terminal.wait_until("the turn to end", |screen| !screen.contains("esc stop")).unwrap();
    assert!(person.keys()[0].starts_with(PRINTED));

    say(&terminal, "/logout");
    terminal.wait_for("isn't asked again").unwrap();
    let runs = person.runs();
    say(&terminal, "second");
    terminal.wait_for("You are signed out.").unwrap();
    terminal.press(Key::Escape).unwrap();
    say(&terminal, "/model here:heron-9");
    wait_for_model(&terminal, "heron-9");
    say(&terminal, "/model blink:test/model");
    wait_for_words(&terminal, "The model stays as it was.");
    say(&terminal, "/usage");
    terminal.wait_for("Last 7 days").unwrap();
    terminal.press(Key::Escape).unwrap();
    assert_eq!((person.runs(), person.keys().len()), (runs, 1), "{}", terminal.screen());
    assert!(
        std::fs::read_to_string(person.stage.home.path().join(".config/blink/config.toml"))
            .unwrap()
            .contains(KEY)
    );
    assert_eq!(leave(terminal), 0);

    // The next start asks it again.
    person.stage.model.push(Reply::text("Again."));
    let ended = person.run(&["-p", "go", "--model", MODEL], &[]).await;
    assert_eq!((ended.code, person.runs() > runs), (Some(0), true), "{}", ended.stderr);
}

/// The service refuses what the command prints. Whoever signs in then passes it over, for the whole session.
#[tokio::test(flavor = "multi_thread")]
async fn a_sign_in_passes_over_the_command() {
    let person = Person::new([]).await;
    person.settings(&json!({"apiKeyHelper": person.line()}));
    let terminal = person.open(&[], &[]);
    // The start asks the account with the printed key.
    terminal.wait_for("Blink Pro").unwrap();
    let runs = person.runs();
    say(&terminal, "/login");
    wait_for_words(&terminal, "You are signed in, and Acme pays");
    person.stage.model.push(Reply::text("With the saved one."));
    say(&terminal, "hello");
    terminal.wait_for("With the saved one.").unwrap();
    assert_eq!((person.keys(), person.runs()), (vec![KEY.to_owned()], runs));
    assert_eq!(leave(terminal), 0);
}

/// Signing in again after a sign-out doesn't bring the command back either.
#[tokio::test(flavor = "multi_thread")]
async fn a_sign_in_after_the_sign_out_pays_with_the_saved_one() {
    let person = Person::new([]).await;
    person.settings(&json!({"apiKeyHelper": person.line(), "apiKeyHelperTtlMs": 0}));
    let terminal = person.open(&[], &[]);
    terminal.wait_for("Blink Pro").unwrap();
    say(&terminal, "/logout");
    terminal.wait_for("isn't asked again").unwrap();
    let runs = person.runs();
    // Nobody can name the workspace now, so the line names the sign-in.
    person.stage.model.route("/api/usage/summary", Reply::error(503, json!({})));
    say(&terminal, "/login");
    wait_for_words(&terminal, "You are signed in, and the saved sign-in \"default\" pays");
    person.stage.model.push(Reply::text("With the saved one."));
    say(&terminal, "hello");
    terminal.wait_for("With the saved one.").unwrap();
    assert_eq!((person.keys(), person.runs()), (vec![KEY.to_owned()], runs));
    assert_eq!(leave(terminal), 0);
}

/// The variable that a sign-in passed over doesn't come back with the next change of the model.
#[tokio::test(flavor = "multi_thread")]
async fn a_variable_stays_passed_over_after_another_provider() {
    let person = Person::new([]).await;
    person.stage.has_models(&[(MODEL, 200_000), ("zai/glm-5.4", 200_000)]);
    let here = FakeModel::start([]).await.unwrap();
    here.route("/v1/models", Reply::json(json!({"data": [{"id": "heron-9", "context_length": 200_000}]})));
    person.settings(&json!({"providers": {"here": {"baseUrl": format!("{}/v1", here.url())}}}));
    let terminal = person.open(&["--model", "here:heron-9"], &[("BLINK_API_KEY", PRINTED)]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    let change = |model: &str, shown: &str| {
        say(&terminal, &format!("/model {model}"));
        wait_for_model(&terminal, shown);
    };
    change("blink:zai/glm-5.4", "glm-5.4");
    person.stage.model.push(Reply::text("The first."));
    say(&terminal, "one");
    terminal.wait_for("The first.").unwrap();
    terminal.wait_until("the turn to end", |screen| !screen.contains("esc stop")).unwrap();
    say(&terminal, "/login");
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    change("here:heron-9", "heron-9");
    change("blink:zai/glm-5.4", "glm-5.4");
    person.stage.model.push(Reply::text("The second."));
    say(&terminal, "two");
    terminal.wait_for("The second.").unwrap();
    assert_eq!(person.keys(), [PRINTED, KEY]);
    assert_eq!(leave(terminal), 0);
}

/// What the company has set stays, whoever signs in.
#[tokio::test(flavor = "multi_thread")]
async fn nobody_passes_over_the_command_of_the_company() {
    let person = Person::new([]).await;
    person.put("company/managed.json", &json!({"apiKeyHelper": person.line()}).to_string());
    person.settings(&json!({"apiKeyHelper": "echo mine"}));
    let company = person.stage.home.path().join("company");
    let terminal = person.open(&[], &[("BLINKCODE_TEST_SYSTEM_FOLDER", company.to_str().unwrap())]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    say(&terminal, "/login");
    wait_for_words(&terminal, "Your company gives the key with apiKeyHelper.");
    person.stage.model.push(Reply::text("The company pays."));
    say(&terminal, "hello");
    terminal.wait_for("The company pays.").unwrap();
    assert_eq!(person.keys(), [printed(1)]);
    assert_eq!(leave(terminal), 0);
}

/// A script in the project waits for a yes. The start says so, and after the yes the next prompt has the key.
#[tokio::test(flavor = "multi_thread")]
async fn a_yes_counts_at_once_for_the_key_for_blink() {
    let person = Person::new([]).await;
    person.stage.write("key.sh", &format!("echo {PRINTED}"));
    person.settings(&json!({"apiKeyHelper": "sh key.sh"}));
    let terminal = person.open(&[], &[]);
    wait_for_words(&terminal, "need your approval");
    terminal.press(Key::Escape).unwrap();
    say(&terminal, "/trust");
    let is_open = |screen: &str| screen.contains("Trust it from now on") && screen.contains("enter");
    terminal.wait_until("the question", is_open).unwrap();
    terminal.type_text("y").unwrap();
    terminal.wait_for("It takes effect now.").unwrap();
    person.stage.model.push(Reply::text("With a key."));
    say(&terminal, "hello");
    terminal.wait_for("With a key.").unwrap();
    assert_eq!(person.keys(), [PRINTED]);
    assert_eq!(leave(terminal), 0);
}
