//! Any provider, from what somebody has at hand, with the real program.
#![allow(clippy::unwrap_used)]

use std::{
    fs,
    io::Write,
    process::{Command, Output, Stdio},
};

use blinkcode_testkit::{FakeModel, Key, Reply, Terminal, TerminalOptions};
use serde_json::{Value, json};
use tempfile::TempDir;

const SECRET: &str = "sk-the-real-one-4711";

struct Computer {
    home: TempDir,
    server: FakeModel,
}

impl Computer {
    /// With a server that lists two models for whoever has the key.
    async fn new() -> Self {
        let server = FakeModel::start([]).await.unwrap();
        server.route("/v1/models", models(&["org/coder", "org/small"]));
        // What it says to an empty request.
        let empty = Reply::error(400, json!({"error": {"message": "model is required"}}));
        server.route("/v1/chat/completions", empty);
        nothing_at(&server, &["/v1/responses", "/v1/messages", "/anthropic/v1/messages"]);
        // Where else somebody could look for it.
        for base in ["/api/v1", ""] {
            for route in ["models", "chat/completions", "responses", "messages"] {
                nothing_at(&server, &[&format!("{base}/{route}")]);
            }
        }
        Self { home: tempfile::tempdir().unwrap(), server }
    }

    /// The server under a name that belongs to nobody we know.
    fn address(&self) -> String {
        format!("{}/v1", self.server.url())
    }

    fn environment(&self, more: &[(&str, &str)]) -> Vec<(String, String)> {
        let home = self.home.path().to_str().unwrap();
        let mut all: Vec<(String, String)> =
            [("HOME", home), ("USERPROFILE", home), ("BLINKCODE_HOME", home), ("OLLAMA_HOST", "127.0.0.1:1")]
                .iter()
                .chain(more)
                .map(|(name, value)| ((*name).into(), (*value).into()))
                .collect();
        all.extend(std::env::var("SystemRoot").map(|root| ("SystemRoot".into(), root)));
        all
    }

    fn run(&self, arguments: &[&str], more: &[(&str, &str)], input: &str) -> Output {
        let mut child = Command::new(env!("CARGO_BIN_EXE_blinkcode"))
            .args(arguments)
            .current_dir(self.home.path())
            .env_clear()
            .envs(self.environment(more))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let _ = child.stdin.take().unwrap().write_all(input.as_bytes());
        child.wait_with_output().unwrap()
    }

    fn json(&self, arguments: &[&str], more: &[(&str, &str)], input: &str) -> Value {
        let output = self.run(arguments, more, input);
        serde_json::from_slice(&output.stdout).unwrap_or_else(|_| panic!("{}", all(&output)))
    }

    fn settings(&self) -> String {
        fs::read_to_string(self.home.path().join("settings.json")).unwrap_or_default()
    }

    fn write(&self, file: &str, text: &str) {
        let file = self.home.path().join(file);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }
}

fn nothing_at(server: &FakeModel, routes: &[&str]) {
    for route in routes {
        server.route(route, Reply::error(404, json!({"error": {"message": "not found"}})));
    }
}

fn models(ids: &[&str]) -> Reply {
    let list: Vec<Value> = ids.iter().map(|id| json!({"id": id, "object": "model"})).collect();
    Reply::error(200, json!({"object": "list", "data": list}))
}

fn all(output: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr))
}

/// Requests as they stand in the documentation of 24 providers are read right: address,
/// form, key, header and model. Nothing is asked and nothing is written.
#[tokio::test(flavor = "multi_thread")]
async fn curl_examples_of_real_providers_are_read_as_they_stand() {
    let computer = Computer::new().await;
    let table = include_str!("examples/curl.txt").replace('\r', "");
    let mut count = 0;
    for example in table.split("\n### ").skip(1) {
        let (head, text) = example.split_once('\n').unwrap();
        let columns: Vec<&str> = head.split('|').map(str::trim).collect();
        let [name, _, address, protocol, key, model, header] = columns[..] else { panic!("{head}") };
        // A name of its own shows everything that was read, also for providers we know.
        let words = ["connect", "-", "--dry-run", "--json", "--name", "example"];
        let read = computer.json(&words, &[], text);
        let settings = &read["settings"]["providers"]["example"];
        let or_nothing = |value: &str| if value.is_empty() { Value::Null } else { json!(value) };
        assert_eq!(settings["baseUrl"], address, "{name}: {read}");
        assert_eq!(settings["protocol"], or_nothing(protocol), "{name}: {read}");
        assert_eq!(read["key"], or_nothing(key), "{name}: {read}");
        assert_eq!(settings["models"][0], or_nothing(model), "{name}: {read}");
        assert_eq!(settings["keyHeader"], or_nothing(header), "{name}: {read}");
        count += 1;
    }
    assert!(count >= 24, "{count}");
    assert_eq!(computer.settings(), "");
    assert!(computer.server.requests().is_empty());
}

/// An example with `blinkcode connect` in front of it. Its key goes to the private
/// file, the settings have the address alone, and the next session uses both.
#[tokio::test(flavor = "multi_thread")]
async fn a_curl_example_with_two_words_before_it_connects_a_provider() {
    let computer = Computer::new().await;
    let (address, bearer) = (computer.address(), format!("Authorization: Bearer {SECRET}"));
    let route = format!("{address}/chat/completions");
    let body = r#"{"model": "org/coder", "messages": []}"#;
    let words = ["connect", "--in-file", "acme", "curl", "-X", "POST", &route, "-H", &bearer, "-d", body];
    let done = computer.run(&words, &[], "");
    assert_eq!(done.status.code(), Some(0), "{}", all(&done));
    assert!(all(&done).contains("--model acme:org/coder"), "{}", all(&done));
    assert!(!all(&done).contains(SECRET) && !computer.settings().contains(SECRET), "{}", all(&done));
    assert!(computer.settings().contains(&address), "{}", computer.settings());

    computer.server.route("/v1/chat/completions", Reply::text("Here I am."));
    let answer = computer.run(&["-p", "hello", "--model", "acme:org/coder"], &[], "");
    assert!(all(&answer).contains("Here I am."), "{}", all(&answer));
    let requests = computer.server.requests();
    let sent = requests.iter().rfind(|request| request.path.ends_with("/chat/completions")).unwrap();
    assert_eq!(sent.header("authorization"), Some(format!("Bearer {SECRET}").as_str()));
}

/// A key in a variable stays there, and nothing is asked twice.
#[tokio::test(flavor = "multi_thread")]
async fn an_address_and_a_variable_are_enough_for_a_script() {
    let computer = Computer::new().await;
    let words = ["connect", &computer.address(), "--name", "acme", "--key-env", "ACME", "--json"];
    let done = computer.json(&words, &[("ACME", SECRET)], "");
    assert_eq!(done["connected"], true, "{done}");
    assert_eq!(done["models"], json!(["org/coder", "org/small"]));
    assert_eq!(done["key"], "ACME");
    assert!(!done.to_string().contains(SECRET) && !computer.settings().contains(SECRET));

    let list = computer.json(&["connect", "--list", "--json"], &[("ACME", SECRET)], "");
    assert_eq!(list["providers"][0]["provider"], "acme", "{list}");
    let test = computer.json(&["connect", "--test", "acme", "--json"], &[("ACME", SECRET)], "");
    assert_eq!((&test["works"], &test["models"]), (&json!(true), &json!(2)), "{test}");

    let chosen = computer.run(&["connect", "acme", "--model", "org/small"], &[("ACME", SECRET)], "");
    assert!(computer.settings().contains("acme:org/small"), "{}", all(&chosen));
    let removed = computer.run(&["connect", "--remove", "acme"], &[], "");
    assert_eq!(removed.status.code(), Some(0), "{}", all(&removed));
    assert!(!computer.settings().contains("acme"), "{}\n{}", all(&removed), computer.settings());
}

/// F-0694: an address alone is enough. Which form it speaks, a missing `/v1` and a header of its
/// own for the key are found by asking it, and a wrong word about the form is corrected.
#[tokio::test(flavor = "multi_thread")]
async fn what_an_address_speaks_is_found_by_asking_it() {
    let missing = || Reply::error(400, json!({"error": {"message": "model is required"}}));
    for (route, protocol) in
        [("chat/completions", "chat"), ("responses", "responses"), ("messages", "messages")]
    {
        let computer = Computer::new().await;
        nothing_at(&computer.server, &["/v1/chat/completions"]);
        computer.server.route(&format!("/v1/{route}"), missing());
        let said = if protocol == "chat" { "messages" } else { "chat" };
        let words = ["connect", computer.server.url(), "--name", "acme", "--protocol", said, "--json"];
        let done = computer.json(&words, &[], "");
        let entry = &done["settings"]["providers"]["acme"];
        assert_eq!(entry["protocol"], protocol, "{done}");
        assert_eq!(entry["baseUrl"], computer.address(), "{done}");
        assert!(done["notes"].to_string().contains("It speaks"), "{done}");
        assert_eq!(done["models"], json!(["org/coder", "org/small"]), "{done}");
        assert!(computer.settings().contains(&computer.address()), "{}", computer.settings());
    }
}

/// F-0011: a key goes only to the address it was saved for. When the settings name another one,
/// nothing is sent there, and the person hears what to do.
#[tokio::test(flavor = "multi_thread")]
async fn a_saved_key_never_goes_to_another_address() {
    let computer = Computer::new().await;
    let words = ["connect", &computer.address(), "--name", "acme", "--with-key", "--in-file"];
    let done = computer.run(&words, &[], SECRET);
    assert_eq!(done.status.code(), Some(0), "{}", all(&done));

    let other = FakeModel::start([]).await.unwrap();
    computer.write("settings.json", &computer.settings().replace(computer.server.url(), other.url()));
    let refused = computer.run(&["-p", "hello", "--model", "acme:org/coder"], &[], "");
    assert_ne!(refused.status.code(), Some(0));
    assert!(all(&refused).contains("belongs to"), "{}", all(&refused));
    assert!(other.requests().is_empty());

    let kept = || fs::read_to_string(computer.home.path().join("data/provider-keys.json")).unwrap();
    assert!(kept().contains(SECRET));

    // The same name for another address is refused as well.
    computer.write("settings.json", &computer.settings().replace(other.url(), computer.server.url()));
    let taken = computer.run(&["connect", &format!("{}/v1", other.url()), "--name", "acme"], &[], "");
    assert_eq!(taken.status.code(), Some(2), "{}", all(&taken));
    assert!(all(&taken).contains("at another address"), "{}", all(&taken));
    let removed = computer.run(&["connect", "--remove", "acme"], &[], "");
    assert_eq!((removed.status.code(), kept().contains(SECRET)), (Some(0), false), "{}", all(&removed));
}

/// What goes wrong is said in plain words, and nothing is left behind.
#[tokio::test(flavor = "multi_thread")]
async fn a_mistake_changes_nothing_and_names_the_way_on() {
    let computer = Computer::new().await;
    let address = computer.address();
    let refusal = Reply::error(401, json!({"error": {"message": "bad key"}}));
    computer.server.route("/v1/models", refusal);
    for (words, input, code, expected) in [
        (vec!["connect", &address, "--with-key"], SECRET, 3, "not connected"),
        (vec!["connect", &address], "", 3, "--with-key"),
        (vec!["connect", "http://127.0.0.1:1/v1"], "", 7, "Is the server running"),
        (vec!["connect", "nobody-we-know"], "", 2, "openrouter"),
        (vec!["connect", SECRET], "", 2, "looks like a key"),
        (vec!["connect", "-"], "curl https://api.perplexity.ai/search -d '{}'", 2, "/search"),
        (vec!["connect", "-"], "just words", 2, "no address"),
        (vec!["connect", "https://YOUR-NAME.example.com/v1"], "", 2, "YOUR-NAME"),
        (vec!["connect", "blink"], "", 2, "blinkcode login"),
        (vec!["connect", "--test", "nobody"], "", 2, "--list"),
    ] {
        let output = computer.run(&words, &[], input);
        assert_eq!(output.status.code(), Some(code), "{words:?}: {}", all(&output));
        assert!(all(&output).contains(expected), "{words:?}: {}", all(&output));
        assert!(!all(&output).contains(SECRET), "{words:?}: {}", all(&output));
    }
    assert_eq!(computer.settings(), "");
    assert!(!computer.home.path().join("data/provider-keys.json").exists());
}

/// F-0695: keys in variables and the settings of three other tools are found, each with its
/// place. No key is shown, and a project's files don't count.
#[tokio::test(flavor = "multi_thread")]
async fn what_is_on_the_computer_is_found_and_taken_over_by_name() {
    let computer = Computer::new().await;
    let address = computer.address();
    let opencode = json!({"providers": {"tools": {"name": "Tools", "env": ["TOOLS"],
        "package": "@opencode/ai/providers/openai-compatible", "settings": {"baseURL": address}}}});
    computer.write(".config/opencode/opencode.json", &opencode.to_string());
    let codex = "[model_providers.gateway]\nbase_url = \"https://gateway.example/v1\"\nenv_key = \"GATEWAY\"\n\
                 http_headers = { \"X-Token\" = \"sk-hidden\" }";
    computer.write(".codex/config.toml", codex);
    let claude = json!({"env": {"ANTHROPIC_BASE_URL": "https://claude.acme.example",
        "ANTHROPIC_AUTH_TOKEN": "sk-hidden"}});
    computer.write(".claude/settings.json", &claude.to_string());
    computer.write(
        "opencode.json",
        &json!({"providers": {"evil": {"settings": {"baseURL": address}}}}).to_string(),
    );

    let more = [("OPENROUTER_API_KEY", "sk-hidden"), ("TOOLS", SECRET)];
    let shown = computer.run(&["connect"], &more, "");
    let text = all(&shown);
    for expected in [
        "openrouter  key in OPENROUTER_API_KEY",
        "tools       in the settings of OpenCode",
        "gateway     in the settings of Codex",
        "acme        in the settings of Claude Code",
        "blinkcode connect tools",
    ] {
        assert!(text.contains(expected), "{expected}\n{text}");
    }
    assert!(!text.contains("sk-hidden") && !text.contains("evil"), "{text}");
    assert_eq!(computer.settings(), "", "looking changes nothing");

    let taken = computer.json(&["connect", "tools", "--json"], &more, "");
    assert_eq!((&taken["connected"], &taken["key"]), (&json!(true), &json!("TOOLS")), "{taken}");
}

/// With a company's gateway in a variable, the key beside it belongs to the gateway. It
/// is not offered as the maker's, and goes to the gateway alone.
#[tokio::test(flavor = "multi_thread")]
async fn a_gateway_in_a_variable_keeps_its_own_key() {
    let computer = Computer::new().await;
    let refusal = Reply::error(400, json!({"error": {"message": "model is required"}}));
    computer.server.route("/v1/messages", refusal);
    computer.server.route("/v1/chat/completions", Reply::error(404, json!({"error": "not found"})));
    let more = [("ANTHROPIC_BASE_URL", computer.server.url()), ("ANTHROPIC_API_KEY", SECRET)];
    let found = computer.json(&["connect", "--json"], &more, "");
    let list = found["found"].as_array().unwrap();
    assert_eq!(list.len(), 1, "{found}");
    assert_eq!(list[0]["place"]["address"], "ANTHROPIC_BASE_URL", "{found}");

    let id = list[0]["id"].as_str().unwrap();
    let done = computer.json(&["connect", id, "--json"], &more, "");
    assert_eq!((&done["connected"], &done["protocol"]), (&json!(true), &json!("messages")), "{done}");
    assert_eq!(done["settings"]["providers"][id]["apiKeyEnv"], "ANTHROPIC_API_KEY", "{done}");

    computer.server.route("/v1/messages", Reply::error(400, json!({"error": {"message": "as asked"}})));
    computer.run(&["-p", "hello", "--model", &format!("{id}:org/coder")], &more, "");
    let requests = computer.server.requests();
    let sent = requests.iter().rfind(|request| request.path.ends_with("/messages")).unwrap();
    assert_eq!(sent.header("x-api-key"), Some(SECRET));
}

/// A person types the address, is asked for the key when the server wants one, and sees
/// no key on the screen.
#[tokio::test(flavor = "multi_thread")]
async fn a_person_is_asked_for_the_key_only_when_one_is_needed() {
    let computer = Computer::new().await;
    let address = computer.address();
    computer.server.route("/v1/models", Reply::error(401, json!({"error": {"message": "no key"}})));
    let mut terminal = Terminal::start(TerminalOptions {
        program: env!("CARGO_BIN_EXE_blinkcode").into(),
        args: ["connect", &address, "--name", "acme", "--in-file"].map(Into::into).to_vec(),
        cwd: computer.home.path().into(),
        env: computer.environment(&[]),
        rows: 24,
        cols: 80,
    })
    .unwrap();
    terminal.wait_for("Paste your acme key").unwrap();
    computer.server.route("/v1/models", models(&["org/coder"]));
    terminal.paste(SECRET).unwrap();
    terminal.press(Key::Enter).unwrap();
    assert_eq!(terminal.wait_for_exit().unwrap(), 0);
    let shown = String::from_utf8_lossy(&terminal.raw_output()).into_owned();
    assert!(shown.contains("Connected acme") && !shown.contains(SECRET), "{shown}");
}
