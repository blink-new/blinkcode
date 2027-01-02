//! Every state in which somebody can start, by a person at a real terminal: none of them may end in
//! words without a next step.

#![allow(clippy::unwrap_used, reason = "a test that can't start its program should fail")]

mod support;

use blinkcode_testkit::look::is_idle;
use blinkcode_testkit::{Answers, FakeModel, Key, Reply, Terminal};
use serde_json::{Value, json};
use support::{person::*, *};

const DEAD: &str = "blnk_ak_DEADDEADDEADDEADDEADDEADDEAD";
const NEW: &str = "blnk_ak_NEWNEWNEWNEWNEWNEWNEWNEWNEW";
const ENDED: &str = "The sign-in saved on this computer no longer works.";
const NOBODY: (&str, &str) = ("BLINK_API_KEY", "");
const OVER_SSH: (&str, &str) = ("SSH_CONNECTION", "10.0.0.1 1 10.0.0.2 22");
/// Nothing listens there, also when the computer of the test has a model of its own.
const NO_LOCAL: (&str, &str) = ("OLLAMA_HOST", "http://127.0.0.1:9");

/// What the `blink` command, or an earlier sign-in, left on this computer.
fn save(stage: &Stage, key: &str) {
    let folder = stage.home.path().join(".config/blink");
    std::fs::create_dir_all(&folder).unwrap();
    let text = format!("[default]\napi_key = \"{key}\"\nworkspace_id = \"wsp_1\"\n");
    std::fs::write(folder.join("config.toml"), text).unwrap();
}

fn saved(stage: &Stage) -> String {
    std::fs::read_to_string(stage.home.path().join(".config/blink/config.toml")).unwrap()
}

/// The service takes no key at all.
fn refuse_all(stage: &Stage) {
    for path in ["/api/v1/ai/key", "/api/v1/ai/credits", "/api/usage/summary"] {
        stage.model.route(path, refusal(401, "invalid_api_key"));
    }
}

fn refusal(status: u16, code: &str) -> Reply {
    Reply::error(status, json!({"error": {"code": code, "message": "No."}}))
}

fn take_all(stage: &Stage) {
    let route = |path: &str, body: Value| stage.model.route(path, Reply::json(body));
    route("/api/v1/ai/key", json!({"data": {"plan": "pro", "is_free_tier": false}}));
    route("/api/v1/ai/credits", json!({"data": {"remaining": 20.0, "plan_credits": 0}}));
    route("/api/usage/summary", json!({"balance": {"workspace": {"id": "wsp_1", "name": "Acme"}}}));
    let new =
        json!({"key": NEW, "workspace_id": "wsp_1", "workspace_name": "Acme", "email": "a@example.com"});
    route("/api/auth/cli-token", new);
}

/// The person comes back from the browser of another computer.
fn finish_in_browser(terminal: &Terminal) {
    terminal.wait_for("Paste here").unwrap();
    let screen: String = terminal.screen().split_whitespace().collect();
    let value = |name: &str| {
        let start = screen.find(&format!("{name}=")).unwrap() + name.len() + 1;
        screen[start..].split('&').next().unwrap().to_owned()
    };
    let (port, state) = (value("port"), value("state"));
    terminal.paste(&format!("http://localhost:{port}/callback?code=c0de&state={state}")).unwrap();
    terminal.wait_for("Pasted,").unwrap();
    terminal.press(Key::Enter).unwrap();
}

/// The keys that went to a model.
fn keys_of(service: &FakeModel) -> Vec<String> {
    let requests = service.requests();
    let asked = requests.iter().filter(|request| request.path.ends_with("/chat/completions"));
    asked.map(|request| request.header("authorization").unwrap_or_default().replace("Bearer ", "")).collect()
}

fn settings(stage: &Stage, value: &Value) {
    let folder = stage.home.path().join("blinkcode");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("settings.json"), value.to_string()).unwrap();
}

/// A provider that has these models.
async fn provider(models: &[&str]) -> FakeModel {
    let service = FakeModel::start([]).await.unwrap();
    let list: Vec<Value> = models.iter().map(|id| json!({"id": id, "object": "model"})).collect();
    service.route("/v1/models", Reply::json(json!({"object": "list", "data": list})));
    service
}

/// The same behind an address of the settings, where the program first looks which form is spoken.
async fn gateway(models: &[&str]) -> FakeModel {
    let service = provider(models).await;
    for path in ["/v1/responses", "/v1/messages", "/anthropic/v1/messages", "/model/info"] {
        service.route(path, Reply::error(404, json!({})));
    }
    looked_at(&service);
    service
}

/// Each look at a gateway asks it once with nothing, and hears what is missing.
fn looked_at(service: &FakeModel) {
    service.push(Reply::error(400, json!({"error": {"message": "messages is required"}})));
}

/// The first prompt after the first screen is answered. That is what each way has to lead to.
fn first_answer(terminal: &Terminal, service: &FakeModel) {
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    service.push(Reply::text("Hello."));
    say(terminal, "hi");
    terminal.wait_for("Hello.").unwrap();
}

// ---- Nobody is signed in ----

/// A key in a variable is offered by its name, and is written nowhere.
#[tokio::test(flavor = "multi_thread")]
async fn without_a_sign_in_a_key_from_a_variable_answers() {
    let (stage, other) = (Stage::new([]).await, gateway(&["z-ai/glm-5.4", "tiny"]).await);
    settings(&stage, &json!({"providers": {"openrouter": {"baseUrl": format!("{}/v1", other.url())}}}));
    let key = ("OPENROUTER_API_KEY", "sk-or-v1-mine");
    let terminal = open(&stage, &[], &[NOBODY, NO_LOCAL, ("BLINKCODE_MODEL", ""), key]);
    terminal.wait_for("OPENROUTER_API_KEY is set").unwrap();
    let screen = terminal.screen();
    assert!(
        screen.contains("Sign in with Blink") && screen.contains("Run a model on this computer"),
        "{screen}"
    );
    terminal.type_text("2").unwrap();
    first_answer(&terminal, &other);
    assert_eq!(keys_of(&other).last().unwrap(), "sk-or-v1-mine");
    assert_eq!(leave(terminal), 0);
    // The next start asks nothing.
    let again = open(&stage, &[], &[NOBODY, NO_LOCAL, ("BLINKCODE_MODEL", ""), key]);
    first_answer(&again, &other);
    assert_eq!(leave(again), 0);
}

/// A pasted key is known by its beginning and shown nowhere.
#[cfg(target_os = "linux")]
#[tokio::test(flavor = "multi_thread")]
async fn without_a_sign_in_a_pasted_key_answers() {
    let (stage, other) = (Stage::new([]).await, gateway(&["deepseek/deepseek-v4.1-flash", "tiny"]).await);
    settings(&stage, &json!({"providers": {"openrouter": {"baseUrl": format!("{}/v1", other.url())}}}));
    let terminal = open(&stage, &[], &[NOBODY, NO_LOCAL, ("BLINKCODE_MODEL", "")]);
    terminal.wait_for("How do you want to connect?").unwrap();
    terminal.paste("sk-or-v1-pasted").unwrap();
    terminal.wait_for("•••  15 characters").unwrap();
    terminal.press(Key::Enter).unwrap();
    first_answer(&terminal, &other);
    assert_eq!(keys_of(&other).last().unwrap(), "sk-or-v1-pasted");
    let raw = String::from_utf8_lossy(&terminal.raw_output()).into_owned();
    assert!(!raw.contains("sk-or-v1-pasted"), "a key is never shown");
    // A test has no keychain, and says so.
    assert!(raw.contains("OPENROUTER_API_KEY"), "the way to keep it is named");
    assert_eq!(leave(terminal), 0);
}

fn openrouter_at(service: &FakeModel) -> Value {
    json!({"providers": {"openrouter": {"baseUrl": format!("{}/v1", service.url())}}})
}

/// Without Blink, and without a model that somebody has chosen.
async fn alone(stage: &Stage, args: &[&str], stdin: Option<&str>) -> Ended {
    let mut command = stage.command(args);
    command.env_remove("BLINK_API_KEY").env_remove("BLINKCODE_MODEL").env(NO_LOCAL.0, NO_LOCAL.1);
    stage.end(command, stdin).await
}

/// 2N2: `login openrouter` saved whatever was pasted, and the next start asked for a key again.
#[tokio::test(flavor = "multi_thread")]
async fn a_key_is_checked_when_it_is_saved_and_answers_at_the_next_start() {
    let (stage, other) = (Stage::new([]).await, gateway(&["z-ai/glm-5.4", "tiny"]).await);
    settings(&stage, &openrouter_at(&other));
    let login = ["login", "openrouter", "--with-key", "--save-in-file"];
    let kept = stage.home.path().join("blinkcode/data/provider-keys.json");
    let list = Reply::json(json!({"data": [{"id": "tiny"}, {"id": "z-ai/glm-5.4"}]}));
    other.route("/v1/models", refusal(401, "invalid_api_key"));
    let refused = alone(&stage, &login, Some("hello")).await;
    assert_eq!(refused.code, Some(3), "{}{}", refused.stdout, refused.stderr);
    assert!(refused.stderr.contains("OpenRouter refused this key"), "{}", refused.stderr);
    assert!(!kept.exists(), "and it is not saved");

    other.route("/v1/models", list);
    let before = other.requests().len();
    let blinks = alone(&stage, &login, Some(NEW)).await;
    assert_eq!(blinks.code, Some(3), "{}{}", blinks.stdout, blinks.stderr);
    assert!(blinks.stderr.contains("That's a Blink key. Blink Code never sends it to OpenRouter."));
    assert_eq!((other.requests().len(), kept.exists()), (before, false), "nobody has got it");

    let saved = alone(&stage, &login, Some("sk-or-v1-mine")).await;
    assert_eq!(saved.code, Some(0), "{}", saved.stderr);
    assert!(saved.stdout.contains("New sessions use openrouter:z-ai/glm-5.4."), "{}", saved.stdout);
    looked_at(&other);
    let status = alone(&stage, &["auth", "status"], None).await;
    assert_eq!(status.code, Some(0), "{}", status.stderr);
    let says =
        "Your model openrouter:z-ai/glm-5.4 runs on your OpenRouter key, saved in a file only you can read";
    assert!(status.stdout.contains(says), "{}", status.stdout);
    looked_at(&other);
    let doctor = alone(&stage, &["doctor"], None).await;
    assert!(
        doctor.stdout.contains(says) && doctor.stdout.contains("OpenRouter accepts your key"),
        "{}",
        doctor.stdout
    );
    assert!(
        !doctor.stdout.contains("PROBLEM") && !doctor.stdout.contains("not signed in"),
        "{}",
        doctor.stdout
    );
    for ended in [&saved, &status, &doctor] {
        assert!(!format!("{}{}", ended.stdout, ended.stderr).contains("sk-or-v1-mine"));
    }

    let terminal = open(&stage, &[], &[NOBODY, NO_LOCAL, ("BLINKCODE_MODEL", "")]);
    first_answer(&terminal, &other);
    assert_eq!(keys_of(&other).last().unwrap(), "sk-or-v1-mine");
    assert_eq!(leave(terminal), 0);

    // It ends at the provider, and that is said where somebody looks.
    other.route("/v1/models", refusal(401, "invalid_api_key"));
    let status = alone(&stage, &["auth", "status"], None).await;
    assert_eq!(status.code, Some(3), "{}", status.stdout);
    assert!(status.stderr.contains("Save another one: blinkcode login openrouter"), "{}", status.stderr);
    let mut status = stage.command(&["auth", "status"]);
    status
        .env_remove("BLINK_API_KEY")
        .env_remove("BLINKCODE_MODEL")
        .env("OPENROUTER_API_KEY", "sk-or-v1-set");
    let status = stage.end(status, None).await;
    assert!(status.stdout.contains("on your OpenRouter key, from OPENROUTER_API_KEY"), "{}", status.stdout);
    assert!(status.stderr.contains("Set another one in OPENROUTER_API_KEY"), "{}", status.stderr);
    let doctor = alone(&stage, &["doctor"], None).await;
    assert!(
        doctor.stdout.contains("PROBLEM") && doctor.stdout.contains("refused this key"),
        "{}",
        doctor.stdout
    );
}

/// 2N2: a key that an earlier version has saved, without a model beside it.
#[tokio::test(flavor = "multi_thread")]
async fn whoever_has_a_saved_key_is_set_up() {
    let (stage, other) = (Stage::new([]).await, gateway(&["z-ai/glm-5.4", "tiny"]).await);
    settings(&stage, &openrouter_at(&other));
    let data = stage.home.path().join("blinkcode/data");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(data.join("provider-keys.json"), r#"{"openrouter": "sk-or-v1-older"}"#).unwrap();
    let status = alone(&stage, &["auth", "status"], None).await;
    assert_eq!(status.code, Some(0), "{}", status.stderr);
    assert!(
        status.stdout.contains("Your OpenRouter key is saved in a file only you can read"),
        "{}",
        status.stdout
    );
    let here = [NOBODY, NO_LOCAL, ("BLINKCODE_MODEL", "")];
    let script = alone(&stage, &["-p", "hi"], None).await;
    assert_eq!(script.code, Some(3), "{}", script.stdout);
    assert!(script.stderr.contains("--model openrouter:MODEL   (its key is saved)"), "{}", script.stderr);
    // One that no longer works is said on the first page, with all of the ways.
    other.route("/v1/models", refusal(401, "invalid_api_key"));
    let terminal = open(&stage, &[], &here);
    terminal.wait_for("Your saved key: OpenRouter refused this key").unwrap();
    terminal.wait_for("How do you want to connect?").unwrap();
    drop(terminal);
    other.route("/v1/models", Reply::json(json!({"data": [{"id": "tiny"}, {"id": "z-ai/glm-5.4"}]})));
    looked_at(&other);
    let terminal = open(&stage, &[], &here);
    first_answer(&terminal, &other);
    wait_for_model(&terminal, "glm-5.4");
    assert_eq!(keys_of(&other).last().unwrap(), "sk-or-v1-older");
    assert_eq!(leave(terminal), 0);
}

/// 2N2: a name that nobody has, and a network that is gone, lose no key without a word.
#[tokio::test]
async fn a_key_that_nobody_can_check_is_saved_with_a_word() {
    let stage = Stage::new([]).await;
    settings(&stage, &json!({"providers": {"openai": {"baseUrl": "http://127.0.0.1:9/v1"}}}));
    let saved =
        alone(&stage, &["login", "openai", "--with-key", "--save-in-file"], Some("sk-proj-mine")).await;
    assert_eq!(saved.code, Some(0), "{}", saved.stderr);
    assert!(saved.stderr.contains("Couldn't check the key. OpenAI: "), "{}", saved.stderr);
    let wrong =
        alone(&stage, &["login", "opnai", "--with-key", "--save-in-file"], Some("sk-proj-mine")).await;
    assert_eq!(wrong.code, Some(2), "{}", wrong.stderr);
    assert!(wrong.stderr.contains("There is no provider \"opnai\"") && wrong.stderr.contains("openai"));
}

/// 3N3: a key can't be taken back from the wrong provider. Where nothing says whose it is, Enter sends it to nobody and
/// says what to press. Where its shape speaks for one of them, that one is marked, and one Enter is enough.
#[cfg(target_os = "linux")]
#[tokio::test(flavor = "multi_thread")]
async fn enter_after_a_key_sends_it_to_nobody_but_the_likely_one() {
    let (made_up, of_deepseek) = ("sk-made-up-0123456789", "sk-0123456789abcdef0123456789abcdef");
    for (key, has_marks) in [(made_up, true), (made_up, false), (of_deepseek, true), (of_deepseek, false)] {
        let is_known = key == of_deepseek;
        let (stage, other) = (Stage::new([]).await, gateway(&["deepseek-v4", "gpt-6.2-sol"]).await);
        let provider = if is_known { "deepseek" } else { "openai" };
        settings(&stage, &json!({"providers": {provider: {"baseUrl": format!("{}/v1", other.url())}}}));
        let terminal = open(&stage, &[], &[NOBODY, NO_LOCAL, ("BLINKCODE_MODEL", "")]);
        terminal.wait_for("How do you want to connect?").unwrap();
        if has_marks {
            terminal.paste(key).unwrap();
        } else {
            // A terminal that puts no marks around a paste.
            terminal.type_text(key).unwrap();
        }
        terminal.wait_for(&format!("{} characters, not shown", key.len())).unwrap();
        terminal.press(Key::Enter).unwrap();
        terminal.wait_for("Whose key is this?").unwrap();
        // This one belongs to the paste.
        terminal.press(Key::Enter).unwrap();
        // As fast as a person, and not once it has counted: many in one moment are a paste, whose line breaks stay in
        // the prompt that comes next.
        let enter = || {
            terminal.press(Key::Enter).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(150));
            false
        };
        if is_known {
            terminal.wait_for("It looks like a key of DeepSeek.").unwrap();
            terminal.wait_for("enter choose").unwrap();
            assert_eq!(other.requests().len(), 0, "nobody has got it");
            // An Enter counts a second after the key was taken. Until then it can be pressed as often as one likes.
            let is_gone = |screen: &str| !screen.contains("Whose key is this?");
            terminal
                .wait_until("Enter to choose the one that is marked", |now| is_gone(now) || enter())
                .unwrap();
        } else {
            terminal.wait_for("1 to 4 choose").unwrap();
            let is_said = |screen: &str| screen.contains("Press 1, 2, 3 or 4: whose key is it?");
            terminal.wait_until("what to press", |now| is_said(now) || enter()).unwrap();
            assert!(terminal.screen().contains("1   OpenAI"), "{}", terminal.screen());
            // An arrow marks the first one, and after it no Enter is on its way any more.
            terminal.press(Key::Down).unwrap();
            terminal.wait_for("enter choose").unwrap();
            assert_eq!(other.requests().len(), 0, "nobody has got it");
            terminal.type_text("1").unwrap();
        }
        terminal.wait_until("an empty prompt", is_idle).unwrap();
        let got = other.requests()[0].header("authorization").unwrap_or_default().to_owned();
        assert_eq!(got, format!("Bearer {key}"));
        assert_eq!(leave(terminal), 0);
    }
}

/// 3N3: the key of a provider that we don't know leads to one that somebody can get at once, and not to a file.
#[tokio::test(flavor = "multi_thread")]
async fn a_key_of_an_unknown_provider_leads_on() {
    let stage = Stage::new([]).await;
    let terminal = open(&stage, &[], &[NOBODY, NO_LOCAL]);
    terminal.wait_for("How do you want to connect?").unwrap();
    // 3N2: a word is answered with what does something.
    terminal.type_text("hello").unwrap();
    terminal.wait_for("Choose 1, 2 or 3, or paste a key").unwrap();
    terminal.paste("0123abcd.ef").unwrap();
    terminal.wait_for("11 characters").unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("Another one").unwrap();
    for _ in 0..11 {
        terminal.press(Key::Down).unwrap();
    }
    let press = |screen: &str| {
        terminal.press(Key::Enter).unwrap();
        screen.contains("https://openrouter.ai/settings/keys")
    };
    terminal.wait_until("the way on", press).unwrap();
    let screen = terminal.wait_for("Paste your API key").unwrap();
    assert!(!screen.contains("baseUrl") && !screen.contains("settings first"), "{screen}");
}

/// 3N3: `--in-file` was read as "from a file", and a key as a part of the command stood on the screen once more.
#[tokio::test]
async fn a_key_or_a_file_behind_the_provider_is_told_where_it_goes() {
    let stage = Stage::new([]).await;
    let file = stage.write("my key.txt", "sk-in-a-file\n");
    let from_file = alone(&stage, &["login", "openai", "--in-file", file.to_str().unwrap()], None).await;
    assert_eq!(from_file.code, Some(2), "{}", from_file.stderr);
    let line =
        if cfg!(windows) { "blinkcode login openai --save-in-file --with-key" } else { "--with-key < '" };
    assert!(
        from_file.stderr.contains(line) && from_file.stderr.contains("my key.txt"),
        "{}",
        from_file.stderr
    );
    for args in [&["login", "openai", "sk-proj-typed"][..], &["login", "sk-proj-typed"]] {
        let typed = alone(&stage, args, None).await;
        assert_eq!(typed.code, Some(2), "{}", typed.stderr);
        let is_told = typed.stderr.contains("Paste it instead") && !typed.stderr.contains("sk-proj-typed");
        assert!(is_told, "{}", typed.stderr);
    }
    let help = alone(&stage, &["login", "--help"], None).await.stdout;
    assert!(
        help.contains("--save-in-file") && !help.contains(" --in-file") && !help.contains("MISPLACED"),
        "{help}"
    );
}

/// N11: a refused key is said in one line, nothing of it stands there, and the next one goes right where the
/// first one went.
#[cfg(target_os = "linux")]
#[tokio::test(flavor = "multi_thread")]
async fn after_a_refused_key_one_stays_where_the_key_goes() {
    let (stage, other) = (Stage::new([]).await, gateway(&["deepseek/deepseek-v4.1-flash", "tiny"]).await);
    settings(&stage, &json!({"providers": {"openrouter": {"baseUrl": format!("{}/v1", other.url())}}}));
    let list = Reply::json(json!({"data": [{"id": "deepseek/deepseek-v4.1-flash"}]}));
    let says = json!({"error": {"message": "Incorrect API key provided: sk-or-v1-*****fused"}});
    other.route("/v1/models", Reply::error(401, says));
    let terminal = open(&stage, &[], &[NOBODY, NO_LOCAL, ("BLINKCODE_MODEL", "")]);
    terminal.wait_for("How do you want to connect?").unwrap();
    terminal.paste("sk-or-v1-refused").unwrap();
    terminal.wait_for("16 characters").unwrap();
    terminal.press(Key::Enter).unwrap();
    // 2N8: with what the provider says about it, and nothing of the key.
    terminal.wait_for("OpenRouter refused this key: Incorrect API key provided").unwrap();
    let screen = terminal.wait_for("Paste your API key").unwrap();
    assert!(!screen.contains("fused\"") && !screen.contains("sk-or"), "{screen}");
    other.route("/v1/models", list);
    terminal.paste("sk-or-v1-good").unwrap();
    terminal.wait_for("13 characters").unwrap();
    terminal.press(Key::Enter).unwrap();
    first_answer(&terminal, &other);
    assert_eq!(keys_of(&other).last().unwrap(), "sk-or-v1-good");
    assert_eq!(leave(terminal), 0);
}

/// N10: beside the browser the page stays, and says which key can be pasted. `BROWSER` is a program that
/// opens nothing.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn the_sign_in_stays_on_the_page() {
    let stage = Stage::new([]).await;
    take_all(&stage);
    let terminal = open(&stage, &[], &[NOBODY, NO_LOCAL, ("BROWSER", "true")]);
    terminal.wait_for("Sign in with Blink").unwrap();
    terminal.press(Key::Enter).unwrap();
    if is_in_a_container() {
        terminal.wait_for("Open this address to sign in").unwrap();
        return;
    }
    let screen = terminal.wait_for("Waiting for you to sign in in the browser").unwrap();
    assert!(
        screen.contains("or paste a Blink key (blnk_ak_")
            && screen.contains("/auth/cli?port=")
            && screen.contains("Then this goes on by itself"),
        "{screen}"
    );
    // 2N3: a computer with a clipboard of its own must not lose what is in it to a test.
    if cfg!(target_os = "linux") {
        terminal.type_text("c").unwrap();
        terminal.wait_for("the address to the terminal's clipboard").unwrap();
        let address = copied(&terminal);
        assert!(address.starts_with(&format!("{}/auth/cli?port=", stage.model.url())), "{address}");
        assert!(address.contains("&code_challenge=") && !address.contains(char::is_whitespace), "{address}");
        let raw = String::from_utf8_lossy(&terminal.raw_output()).into_owned();
        assert!(raw.contains(&format!(";{address}\x1b\\")), "one link over all its rows");
    }
    // One can go back and begin again.
    terminal.press(Key::Escape).unwrap();
    terminal.wait_for("How do you want to connect?").unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("Waiting for you to sign in in the browser").unwrap();
    terminal.paste("not a key").unwrap();
    terminal.wait_for("9 characters").unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal
        .wait_until("what is wrong with it", |screen| {
            screen.contains("Waiting for you to sign in")
                && !screen.contains("characters")
                && screen.contains(" ! ")
        })
        .unwrap();
    terminal.paste(NEW).unwrap();
    terminal.wait_for(&format!("{} characters", NEW.len())).unwrap();
    terminal.press(Key::Enter).unwrap();
    first_answer(&terminal, &stage.model);
    assert!(saved(&stage).contains(NEW));
    assert_eq!(leave(terminal), 0);
}

/// Somebody types a key, and the sign-in in the browser is through before they are at its end. The rest goes into no
/// prompt and no file.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn the_rest_of_a_key_goes_nowhere_when_the_browser_was_faster() {
    let stage = Stage::new([]).await;
    take_all(&stage);
    let terminal = open(&stage, &[], &[NOBODY, NO_LOCAL, ("BROWSER", "true")]);
    terminal.wait_for("Sign in with Blink").unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("Waiting for you to sign in in the browser").unwrap();
    let screen: String = terminal.screen().split_whitespace().collect();
    let value = |name: &str| {
        let start = screen.find(&format!("{name}=")).unwrap() + name.len() + 1;
        let end = |letter: char| !(letter.is_ascii_alphanumeric() || "-_".contains(letter));
        screen[start..].split(end).next().unwrap().to_owned()
    };
    let (port, state) = (value("port"), value("state"));
    terminal.type_text("blnk_ak_0123").unwrap();
    terminal.wait_for("12 characters").unwrap();
    let back = format!("GET /callback?code=c0de&state={state} HTTP/1.1\r\nHost: localhost:{port}\r\n\r\n");
    let mut browser = std::net::TcpStream::connect(format!("127.0.0.1:{port}")).unwrap();
    std::io::Write::write_all(&mut browser, back.as_bytes()).unwrap();
    terminal.wait_for("You are signed in, so the key isn't needed").unwrap();
    terminal.type_text("heronheron").unwrap();
    terminal.paste("heronheron").unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    first_answer(&terminal, &stage.model);
    assert!(!String::from_utf8_lossy(&terminal.raw_output()).contains("heron"), "{}", terminal.screen());
    assert!(saved(&stage).contains(NEW));
    assert_eq!(leave(terminal), 0);
}

/// N10: nobody is sent to a browser that can't load the page.
#[tokio::test(flavor = "multi_thread")]
async fn without_a_network_the_sign_in_says_so_at_once() {
    let stage = Stage::new([]).await;
    let gone = ("BLINK_APP_URL", "http://127.0.0.1:9");
    let terminal = open(&stage, &[], &[NOBODY, NO_LOCAL, gone, ("BROWSER", "true")]);
    terminal.wait_for("Sign in with Blink").unwrap();
    terminal.press(Key::Enter).unwrap();
    let screen = terminal.wait_for("127.0.0.1").unwrap();
    assert!(screen.contains("How do you want to connect?") && !screen.contains("Paste here"), "{screen}");
}

/// N15: most servers have no keychain, and what the system says about that helps nobody.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_computer_without_a_keychain_is_told_in_words() {
    let stage = Stage::new([]).await;
    stage.has_openai_nowhere();
    let mut login = stage.command(&["login", "openai", "--with-key"]);
    // The real way there, with nobody at its end.
    login.env(KEYCHAIN, "system").env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nowhere");
    let ended = stage.end(login, Some("sk-mine")).await;
    assert_eq!(ended.code, Some(1), "{}", ended.stderr);
    assert!(
        ended.stderr.contains("this computer has none") && ended.stderr.contains("--save-in-file"),
        "{}",
        ended.stderr
    );
    assert!(!ended.stderr.contains("bus"), "{}", ended.stderr);
}

/// Typed by hand, on every system: how much there is stands on the screen, and nothing of it.
#[tokio::test(flavor = "multi_thread")]
async fn a_typed_key_is_counted_and_never_shown() {
    let stage = Stage::new([]).await;
    take_all(&stage);
    let terminal = open(&stage, &[], &[NOBODY, NO_LOCAL]);
    terminal.wait_for("How do you want to connect?").unwrap();
    // 2N7: a word is no key. The next one begins with a number, and that chooses nothing.
    terminal.type_text("hello").unwrap();
    terminal.press(Key::Down).unwrap();
    terminal.type_text("2blnk_ak_0123456789").unwrap();
    let screen = terminal.wait_for("19 characters, not shown").unwrap();
    assert!(screen.contains("enter use this key"), "{screen}");
    terminal.press(Key::Escape).unwrap();
    terminal.wait_for("esc quit").unwrap();
    terminal.type_text(NEW).unwrap();
    terminal.wait_for(&format!("{} characters, not shown", NEW.len())).unwrap();
    terminal.press(Key::Enter).unwrap();
    first_answer(&terminal, &stage.model);
    assert_eq!(keys_of(&stage.model), [NEW]);
    assert!(!String::from_utf8_lossy(&terminal.raw_output()).contains(NEW));
    assert_eq!(leave(terminal), 0);
}

/// For a screen reader: each page once and in words, without a single code for the terminal. What is typed
/// is said to be there, and nothing of it is shown.
#[tokio::test(flavor = "multi_thread")]
async fn the_first_page_in_words() {
    let (stage, other) = (Stage::new([]).await, gateway(&["z-ai/glm-5.4", "tiny"]).await);
    settings(&stage, &json!({"providers": {"openrouter": {"baseUrl": format!("{}/v1", other.url())}}}));
    let key = ("OPENROUTER_API_KEY", "sk-or-v1-mine");
    let terminal = open(&stage, &["--plain"], &[NOBODY, NO_LOCAL, ("BLINKCODE_MODEL", ""), key]);
    let screen = terminal.wait_for("Type a number from 1 to 3. Esc leaves.").unwrap();
    assert!(screen.contains("2. Use my own API key: OPENROUTER_API_KEY is set"), "{screen}");
    // 2N14: nothing is shown here, so nobody is told of dots.
    assert!(
        !screen.contains("dots") && screen.contains("or paste a key right here. What you type is not shown.")
    );
    terminal.type_text("sk-abc").unwrap();
    terminal.wait_for("Enter takes it as your key").unwrap();
    terminal.press(Key::Escape).unwrap();
    terminal.wait_for("It is dropped.").unwrap();
    let raw = String::from_utf8_lossy(&terminal.raw_output()).into_owned();
    // The console of Windows writes codes of its own.
    let has_codes = raw.contains('\u{1b}') && !cfg!(windows);
    assert!(!has_codes && !raw.contains("sk-abc"), "{raw:?}");
    assert_eq!(raw.matches("How do you want to connect?").count(), 1, "{raw}");
    terminal.type_text("2").unwrap();
    other.push(Reply::text("Hello."));
    terminal.wait_for("Type what you want done").unwrap();
    terminal.type_text("hi").unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("Hello.").unwrap();
    assert_eq!(keys_of(&other).last().unwrap(), "sk-or-v1-mine");
}

/// In the terminal's own scrollback the page stands below what was there, and nothing is left of it.
#[tokio::test(flavor = "multi_thread")]
async fn the_first_page_in_the_scrollback() {
    let (stage, other) = (Stage::new([]).await, gateway(&["z-ai/glm-5.4", "tiny"]).await);
    settings(&stage, &json!({"providers": {"openrouter": {"baseUrl": format!("{}/v1", other.url())}}}));
    let key = ("OPENROUTER_API_KEY", "sk-or-v1-mine");
    let terminal = open(&stage, &["--inline"], &[NOBODY, NO_LOCAL, ("BLINKCODE_MODEL", ""), key]);
    terminal.wait_for("esc quit").unwrap();
    // The same page is drawn over itself.
    terminal.press(Key::Down).unwrap();
    terminal.press(Key::Up).unwrap();
    terminal.press(Key::Down).unwrap();
    // A look in the middle of drawing sees only a part of it.
    let is_one_page = |screen: &str| {
        screen.matches("How do you want to connect?").count() == 1 && screen.contains("esc quit")
    };
    terminal.wait_until("one page, and all of it", is_one_page).unwrap();
    assert!(!String::from_utf8_lossy(&terminal.raw_output()).contains("\u{1b}[?1049h"));
    terminal.press(Key::Enter).unwrap();
    first_answer(&terminal, &other);
    assert!(!terminal.scrollback().contains("How do you want"), "{}", terminal.screen());
    assert_eq!(leave(terminal), 0);
}

/// The page opens over a session, too. Afterwards the keys and the size of the window are the session's again.
#[tokio::test(flavor = "multi_thread")]
async fn a_session_gets_its_terminal_back_from_the_page() {
    let stage = Stage::new([]).await;
    take_all(&stage);
    refuse_all(&stage);
    save(&stage, DEAD);
    let terminal = open(&stage, &[], &[NOBODY, NO_LOCAL, OVER_SSH]);
    terminal.wait_for(ENDED).unwrap();
    terminal.wait_for("enter").unwrap();
    terminal.press(Key::Down).unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("Paste your API key").unwrap();
    terminal.press(Key::Escape).unwrap();
    terminal.wait_until("the prompt to be back", is_idle).unwrap();
    terminal.resize(70, 30).unwrap();
    terminal
        .wait_until("the new size", |screen| screen.lines().all(|line| line.chars().count() <= 70))
        .unwrap();
    terminal.type_text("still here").unwrap();
    terminal.wait_for_marked("still here").unwrap();
}

/// The window gets another size after the page has opened its screen and before anything is on it. That is a
/// moment of 30 ms in a terminal that says nothing about itself, and Windows does it each time.
#[tokio::test(flavor = "multi_thread")]
async fn a_new_size_before_the_first_picture_loses_no_page() {
    let stage = Stage::new([]).await;
    take_all(&stage);
    for cols in [90, 95, 110] {
        // The console of Windows itself waits for this one answer.
        let terminal = open_in(Answers::cursor(), &stage, &[], &[NOBODY, NO_LOCAL]);
        let has_opened = |_: &str| terminal.raw_output().windows(8).any(|code| code == b"\x1b[?1049h");
        terminal.wait_until("the screen to open", has_opened).unwrap();
        terminal.resize(35, cols).unwrap();
        terminal.wait_for("How do you want to connect?").unwrap();
    }
}

/// Nothing runs yet. The page says what to start, and goes on by itself when it runs.
#[tokio::test(flavor = "multi_thread")]
async fn without_a_sign_in_a_model_on_this_computer_answers() {
    let (stage, local) = (Stage::new([]).await, FakeModel::start([]).await.unwrap());
    local.route("/v1/models", Reply::error(503, json!({})));
    let here = ("OLLAMA_HOST", local.url());
    let terminal = open(&stage, &[], &[NOBODY, here, ("BLINKCODE_MODEL", "")]);
    terminal.wait_for("Run a model on this computer").unwrap();
    terminal.type_text("3").unwrap();
    terminal.wait_for("Start Ollama or LM Studio").unwrap();
    local.route("/v1/models", Reply::json(json!({"object": "list", "data": [{"id": "qwen3.5"}]})));
    first_answer(&terminal, &local);
    assert_eq!(leave(terminal), 0);
}

/// With the plan of the person who signs in there are no models: the page with the plans, and the
/// other two ways, come right then.
#[tokio::test(flavor = "multi_thread")]
async fn whoever_signs_in_on_the_free_plan_is_told_at_once() {
    let stage = Stage::new([]).await;
    take_all(&stage);
    stage.model.route("/api/v1/ai/key", Reply::json(json!({"data": {"plan": "free", "is_free_tier": true}})));
    let terminal = open(&stage, &[], &[NOBODY, NO_LOCAL, OVER_SSH]);
    terminal.wait_for("Sign in with Blink").unwrap();
    terminal.press(Key::Enter).unwrap();
    finish_in_browser(&terminal);
    terminal.wait_for("The Free plan has no models yet").unwrap();
    let screen = terminal.wait_for("See the paid plans").unwrap();
    assert!(screen.contains("Use my own API key"), "{screen}");
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("/pricing").unwrap();
    take_all(&stage);
    first_answer(&terminal, &stage.model);
    assert_eq!(leave(terminal), 0);
}

/// It can be a command that somebody expects, and a model costs money.
#[tokio::test(flavor = "multi_thread")]
async fn a_single_word_waits_for_enter_and_a_sentence_does_not() {
    let stage = Stage::new([Reply::text("Hello.")]).await;
    let terminal = open(&stage, &["setup"], &[]);
    let is_in_prompt = |screen: &str| {
        screen.lines().any(|line| line.trim().strip_prefix('›').is_some_and(|text| text.trim() == "setup"))
    };
    terminal.wait_until("the word in the prompt", is_in_prompt).unwrap();
    until_looked(&stage, &terminal);
    assert!(stage.asked().is_empty(), "nothing goes out by itself");
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("Hello.").unwrap();
    assert_eq!(leave(terminal), 0);
    for args in [&["fix the tests"][..], &["--", "setup"]] {
        stage.model.push(Reply::text("Good morning."));
        let terminal = open(&stage, args, &[]);
        terminal.wait_for("Good morning.").unwrap();
        assert_eq!(leave(terminal), 0);
    }
}

// ---- A key that is dead ----

/// The owner's own first start: the shared file has a key that was revoked. It is said before
/// anybody has typed in vain, and the new sign-in takes its place.
#[tokio::test(flavor = "multi_thread")]
async fn a_dead_sign_in_is_said_at_the_start_and_replaced() {
    let stage = Stage::new([]).await;
    take_all(&stage);
    refuse_all(&stage);
    save(&stage, DEAD);
    let terminal = open(&stage, &[], &[NOBODY, OVER_SSH]);
    terminal.wait_for(ENDED).unwrap();
    let screen = terminal.wait_for("enter").unwrap();
    for way in
        ["The blink command uses it too", "Sign in with Blink", "Use my own API key", "on this computer"]
    {
        assert!(screen.contains(way), "{way}: {screen}");
    }
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("Paste here").unwrap();
    take_all(&stage);
    finish_in_browser(&terminal);
    terminal.wait_for("You are signed in").unwrap();
    first_answer(&terminal, &stage.model);
    assert_eq!(keys_of(&stage.model), [NEW]);
    assert!(saved(&stage).contains(NEW) && !saved(&stage).contains(DEAD));
    assert_eq!(leave(terminal), 0);
}

/// Instead of signing in again: a model of somebody else, in the same start.
#[tokio::test(flavor = "multi_thread")]
async fn a_dead_sign_in_can_be_left_for_a_model_on_this_computer() {
    let (stage, local) = (Stage::new([]).await, provider(&["qwen3.5"]).await);
    refuse_all(&stage);
    save(&stage, DEAD);
    let terminal = open(&stage, &[], &[NOBODY, ("OLLAMA_HOST", local.url())]);
    terminal.wait_for(ENDED).unwrap();
    terminal.wait_for("enter").unwrap();
    terminal.press(Key::Down).unwrap();
    terminal.press(Key::Down).unwrap();
    terminal.press(Key::Enter).unwrap();
    wait_for_model(&terminal, "qwen3.5");
    first_answer(&terminal, &local);
    assert!(saved(&stage).contains(DEAD), "nobody asked to touch it");
    assert_eq!(leave(terminal), 0);
}

/// The variable is named, and passed over after a yes. The saved sign-in works, so nobody has to
/// sign in, and the prompt goes out again by itself.
#[tokio::test(flavor = "multi_thread")]
async fn a_dead_key_in_the_variable_is_named_and_passed_over() {
    let stage = Stage::new([]).await;
    save(&stage, NEW);
    let terminal = open(&stage, &[], &[("BLINK_API_KEY", DEAD), OVER_SSH]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    until_looked(&stage, &terminal);
    refuse_all(&stage);
    stage.model.push(refusal(401, "invalid_api_key"));
    say(&terminal, "count");
    terminal.wait_for("The key in the variable BLINK_API_KEY no longer works.").unwrap();
    terminal.wait_for("enter").unwrap();
    take_all(&stage);
    stage.model.push(Reply::text("Counted."));
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("Counted.").unwrap();
    assert_eq!(keys_of(&stage.model), [DEAD, NEW]);
    assert_eq!(leave(terminal), 0);
}

/// The key works and may not run models.
#[tokio::test(flavor = "multi_thread")]
async fn a_key_without_rights_for_ai_leads_to_a_way() {
    let stage = Stage::new([]).await;
    save(&stage, DEAD);
    for path in ["/api/v1/ai/key", "/api/v1/ai/credits"] {
        stage.model.route(path, refusal(403, "insufficient_scope"));
    }
    let terminal = open(&stage, &[], &[NOBODY, OVER_SSH]);
    let screen = terminal.wait_for("Use my own API key").unwrap();
    assert!(screen.contains("The sign-in saved on this computer"), "{screen}");
    assert!(screen.contains("Sign in with Blink"), "{screen}");
    terminal.wait_for("enter").unwrap();
    terminal.press(Key::Escape).unwrap();
    assert_eq!(leave(terminal), 0);
}

/// Nothing is left to pay with.
#[tokio::test(flavor = "multi_thread")]
async fn used_up_money_is_said_at_the_start_with_the_page() {
    let stage = Stage::new([]).await;
    save(&stage, NEW);
    let nothing = json!({"data": {"remaining": 0.0, "plan_credits": 0}});
    stage.model.route("/api/v1/ai/credits", Reply::json(nothing));
    let terminal = open(&stage, &[], &[NOBODY, OVER_SSH]);
    terminal.wait_for("Your AI balance and your plan credits are used up.").unwrap();
    let screen = terminal.wait_for("enter").unwrap();
    assert!(screen.contains("/ai/balance") && screen.contains("Use my own API key"), "{screen}");
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("Waiting for you to finish in the browser").unwrap();
    take_all(&stage);
    terminal.wait_for("It is done").unwrap();
    first_answer(&terminal, &stage.model);
    assert_eq!(leave(terminal), 0);
}

// ---- Nobody answers ----

/// A service that is down says nothing about the key: nobody is told to sign in again.
#[tokio::test(flavor = "multi_thread")]
async fn a_service_that_is_down_is_not_taken_for_a_dead_key() {
    let stage = Stage::new([]).await;
    save(&stage, NEW);
    for path in ["/api/v1/ai/key", "/api/v1/ai/credits", "/api/usage/summary"] {
        stage.model.route(path, Reply::error(503, json!({})));
    }
    let terminal = open(&stage, &[], &[NOBODY, OVER_SSH]);
    terminal.wait_for("Blink can't be reached").unwrap();
    let screen = terminal.wait_for("Try again").unwrap();
    assert!(!screen.contains("no longer works") && !screen.contains("Sign in with Blink"), "{screen}");
    assert!(screen.contains("on this computer"), "{screen}");
    terminal.wait_for("enter").unwrap();
    take_all(&stage);
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("Blink answers").unwrap();
    first_answer(&terminal, &stage.model);
    assert_eq!(leave(terminal), 0);
}

/// The same without any network.
#[tokio::test(flavor = "multi_thread")]
async fn without_a_network_a_model_on_this_computer_is_offered() {
    let stage = Stage::new([]).await;
    save(&stage, NEW);
    let nowhere = "http://127.0.0.1:9";
    let more = [NOBODY, ("BLINK_APIS_URL", nowhere), ("BLINK_APP_URL", nowhere), OVER_SSH];
    let terminal = open(&stage, &[], &more);
    terminal.wait_for("Blink can't be reached").unwrap();
    let screen = terminal.wait_for("Run a model on this computer").unwrap();
    assert!(!screen.contains("no longer works"), "{screen}");
    terminal.wait_for("enter").unwrap();
    terminal.press(Key::Escape).unwrap();
    assert_eq!(leave(terminal), 0);
}

// ---- Nobody can be asked ----

/// `-p`, `doctor` and `auth` say whose key it is, and the one command that helps.
#[tokio::test(flavor = "multi_thread")]
async fn a_script_is_told_whose_key_is_dead_and_what_helps() {
    let stage = Stage::new([]).await;
    refuse_all(&stage);
    save(&stage, DEAD);
    for args in [&["-p", "hi"][..], &["doctor"], &["auth", "status"]] {
        for (key, place, helps) in [
            ("", "the sign-in saved on this computer", "blinkcode login"),
            (DEAD, "the key in the variable BLINK_API_KEY", "unset BLINK_API_KEY"),
        ] {
            stage.model.push(refusal(401, "invalid_api_key"));
            let mut command = stage.command(args);
            command.env("BLINK_API_KEY", key);
            if key.is_empty() {
                command.env_remove("BLINK_API_KEY");
            }
            let ended = stage.end(command, None).await;
            let said = format!("{}{}", ended.stdout, ended.stderr);
            assert_ne!(ended.code, Some(0), "{args:?}: {said}");
            assert!(said.contains(place) && said.contains(helps), "{args:?}: {said}");
            assert!(!said.contains(DEAD), "{args:?}: {said}");
        }
    }
}

/// Nobody is signed in: the three ways, each with its line to type.
#[tokio::test(flavor = "multi_thread")]
async fn a_script_without_a_sign_in_is_told_the_three_ways() {
    let stage = Stage::new([]).await;
    let mut command = stage.command(&["-p", "hi"]);
    command.env_remove("BLINK_API_KEY").env("OLLAMA_HOST", NO_LOCAL.1);
    let ended = stage.end(command, None).await;
    assert_eq!(ended.code, Some(3), "{}", ended.stderr);
    for line in ["blinkcode login", "--model openrouter:", "--model ollama:"] {
        assert!(ended.stderr.contains(line), "{line}: {}", ended.stderr);
    }
}

/// The service explains with each call that plan credits paid. A person reads it once.
#[tokio::test(flavor = "multi_thread")]
async fn plan_credits_are_named_once_in_one_line() {
    let long = "Plan credits paid for this, because the AI balance could not. They pay 3.33 times as much.";
    let paid = || {
        Reply::chunks(vec![
            json!({"choices": [{"index": 0, "delta": {"content": "Hi."}, "finish_reason": "stop"}]}),
            json!({"choices": [], "usage": {"prompt_tokens": 1, "completion_tokens": 1, "cost": 0.025,
                "credits": 0.1, "paid_with": "plan_credits", "notice": long}}),
        ])
    };
    let stage = Stage::new([paid(), paid()]).await;
    let (first, second) = (stage.run(&["-p", "hi"]).await, stage.run(&["-p", "hi"]).await);
    assert!(first.stderr.contains("Paid from your plan credits · blinkcode usage"), "{}", first.stderr);
    assert!(!first.stderr.contains("3.33"), "{}", first.stderr);
    assert!(!second.stderr.contains("lan credits"), "{}", second.stderr);
}

/// 5A4: the model that somebody chose has no key here, so no session starts. Each way out of that leads to a prompt
/// that is answered: the sign-in, a key of one's own, and a key that came from another window, with `/new`.
#[tokio::test(flavor = "multi_thread")]
async fn whoever_could_not_start_can_go_on_from_there() {
    for way in ["/login", "own key", "/new"] {
        let (stage, other) = (Stage::new([]).await, gateway(&["z-ai/glm-5.4", "tiny"]).await);
        settings(&stage, &openrouter_at(&other));
        take_all(&stage);
        let terminal = open(&stage, &["--model", "openrouter:z-ai/glm-5.4"], &[NOBODY, NO_LOCAL, OVER_SSH]);
        terminal.wait_for("Use my own API key").unwrap();
        terminal.wait_for("enter choose").unwrap();
        if way == "own key" {
            terminal.type_text("2").unwrap();
            terminal.wait_for("Paste your API key").unwrap();
            terminal.paste("sk-or-v1-mine").unwrap();
            terminal.wait_for("13 characters").unwrap();
            terminal.press(Key::Enter).unwrap();
            first_answer(&terminal, &other);
            assert_eq!(keys_of(&other).last().unwrap(), "sk-or-v1-mine");
            assert_eq!(leave(terminal), 0);
            continue;
        }
        terminal.press(Key::Escape).unwrap();
        terminal.wait_until("an empty prompt", is_idle).unwrap();
        // A prompt is held, and not lost.
        say(&terminal, "fix the bug");
        terminal.wait_for("Nobody is signed in    /login").unwrap();
        terminal.press(Key::Ctrl('u')).unwrap();
        terminal.wait_until("an empty prompt", is_idle).unwrap();
        if way == "/new" {
            let login = ["login", "openrouter", "--with-key", "--save-in-file"];
            let kept = alone(&stage, &login, Some("sk-or-v1-mine")).await;
            assert_eq!(kept.code, Some(0), "{}", kept.stderr);
            say(&terminal, "/new");
            first_answer(&terminal, &other);
        } else {
            say(&terminal, "/login");
            finish_in_browser(&terminal);
            first_answer(&terminal, &stage.model);
        }
        let screen = terminal.screen();
        assert!(!screen.contains("Nobody is signed in"), "{way}: {screen}");
        // Commands are heard again, too.
        say(&terminal, "/context");
        terminal.wait_for("In use").unwrap();
        terminal.press(Key::Escape).unwrap();
        assert_eq!(leave(terminal), 0);
    }
}
