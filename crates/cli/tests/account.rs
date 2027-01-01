//! Signing in and out with the real program, a scripted service and a home folder of its own.
#![allow(clippy::unwrap_used)]

use std::{
    fs,
    io::Write,
    path::PathBuf,
    process::{Command, Output, Stdio},
};

use blinkcode_testkit::{FakeModel, Key, Reply, Terminal, TerminalOptions, look::is_idle};
use serde_json::{Value, json};
use tempfile::TempDir;

const KEY: &str = "blnk_ak_1111111111111111one1";
const OTHER: &str = "blnk_ak_2222222222222222two2";

struct Computer {
    home: TempDir,
    service: FakeModel,
}

impl Computer {
    async fn new(plan: &str) -> Self {
        let service = FakeModel::start([]).await.unwrap();
        let key = json!({"data": {"plan": plan, "is_free_tier": plan == "free", "usage_monthly": 1.2}});
        service.route("/api/v1/ai/key", Reply::error(200, key));
        let credits = json!({"data": {"remaining": 21.8, "plan_credits": 74.5}});
        service.route("/api/v1/ai/credits", Reply::error(200, credits));
        let summary = json!({"balance": {"workspace": {"id": "wsp_1", "name": "Acme"}}});
        service.route("/api/usage/summary", Reply::error(200, summary));
        let new =
            json!({"key": KEY, "workspace_id": "wsp_1", "workspace_name": "Acme", "email": "a@example.com"});
        service.route("/api/auth/cli-token", Reply::error(200, new));
        Self { home: tempfile::tempdir().unwrap(), service }
    }

    /// The whole environment: nothing of the machine that runs the test gets in.
    fn environment(&self, more: &[(&str, &str)]) -> Vec<(String, String)> {
        let home = self.home.path().to_str().unwrap();
        let url = self.service.url();
        let mut all = vec![
            ("HOME", home),
            ("USERPROFILE", home),
            ("BLINKCODE_HOME", home),
            ("BLINK_APP_URL", url),
            ("BLINK_APIS_URL", url),
            ("BLINKCODE_CONSOLE_URL", url),
            ("BLINKCODE_TEST_KEYCHAIN", "none"),
        ];
        all.extend_from_slice(more);
        let mut all: Vec<(String, String)> = all.into_iter().map(|(k, v)| (k.into(), v.into())).collect();
        // Windows opens no socket without it.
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
        // A command that reads no input may be gone already.
        let _ = child.stdin.take().unwrap().write_all(input.as_bytes());
        child.wait_with_output().unwrap()
    }

    fn terminal(&self, arguments: &[&str], more: &[(&str, &str)]) -> Terminal {
        // Wide enough for the whole address: a Windows console breaks a longer line by itself.
        self.terminal_of(arguments, more, 300)
    }

    fn terminal_of(&self, arguments: &[&str], more: &[(&str, &str)], cols: u16) -> Terminal {
        Terminal::start(TerminalOptions {
            program: env!("CARGO_BIN_EXE_blinkcode").into(),
            args: arguments.iter().map(|word| (*word).into()).collect(),
            cwd: self.home.path().into(),
            env: self.environment(more),
            rows: 24,
            cols,
        })
        .unwrap()
    }

    /// Nobody in a test asks the real OpenAI whether a key works.
    fn has_openai_nowhere(&self) {
        let nowhere = json!({"providers": {"openai": {"baseUrl": "http://127.0.0.1:9/v1"}}});
        fs::write(self.home.path().join("settings.json"), nowhere.to_string()).unwrap();
    }

    fn file(&self) -> PathBuf {
        self.home.path().join(".config/blink/config.toml")
    }

    fn saved(&self) -> String {
        fs::read_to_string(self.file()).unwrap_or_default()
    }
}

fn out(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).unwrap()
}

fn err(output: &Output) -> String {
    String::from_utf8(output.stderr.clone()).unwrap()
}

/// F-0003, CC-010, CC-011, CC-012, CX-028, MODEL-294
#[tokio::test(flavor = "multi_thread")]
async fn a_key_from_a_pipe_signs_in_and_out() {
    let computer = Computer::new("starter").await;
    let signed_out = computer.run(&["auth", "status"], &[], "");
    assert_eq!(signed_out.status.code(), Some(3));
    assert!(err(&signed_out).contains("Run `blinkcode login`"), "{}", err(&signed_out));

    let login = computer.run(&["login", "--with-key"], &[], &format!("{KEY}\n"));
    assert!(login.status.success(), "{}", err(&login));
    assert_eq!(out(&login), "Signed in to Acme. Your AI balance pays.\n");
    assert!(computer.saved().contains(KEY));

    let status = computer.run(&["auth", "status", "--json"], &[], "");
    assert!(status.status.success());
    let status: Value = serde_json::from_str(&out(&status)).unwrap();
    assert_eq!(status["signed_in"], true);
    assert_eq!((&status["source"], &status["profile"]), (&json!("profile"), &json!("default")));
    assert_eq!((&status["workspace"]["name"], &status["plan"]), (&json!("Acme"), &json!("starter")));
    assert_eq!((&status["balance_usd"], &status["plan_credits"]), (&json!(21.8), &json!(74.5)));
    let text = out(&computer.run(&["auth", "status"], &[], ""));
    assert!(text.contains("AI balance: $21.80, and 74.5 plan credits"), "{text}");
    assert!(!text.contains(KEY) && text.contains("blnk_ak_…one1"), "{text}");

    let logout = computer.run(&["logout"], &[], "");
    assert!(out(&logout).contains("The key itself still works until you delete it"), "{}", out(&logout));
    assert!(!computer.saved().contains(KEY));
    assert_eq!(computer.run(&["auth", "status"], &[], "").status.code(), Some(3));
}

/// MODEL-283, MODEL-052
#[tokio::test(flavor = "multi_thread")]
async fn a_bad_key_leaves_the_good_one() {
    let computer = Computer::new("pro").await;
    computer.run(&["login", "--with-key"], &[], KEY);
    let wrong_kind = computer.run(&["login", "--with-key"], &[], "blnk_sk_0123456789abcdef");
    assert_eq!(wrong_kind.status.code(), Some(1));
    assert!(err(&wrong_kind).contains("a project's secret key"));

    let refusing = Computer::new("pro").await;
    let refusal = json!({"error": {"message": format!("Unknown key {OTHER}"), "code": "invalid_api_key"}});
    let strict = FakeModel::start((0..3).map(|_| Reply::error(401, refusal.clone()))).await.unwrap();
    let more = [("BLINK_APP_URL", strict.url()), ("BLINK_APIS_URL", strict.url())];
    let refused = refusing.run(&["login", "--with-key"], &more, OTHER);
    assert_eq!(refused.status.code(), Some(1));
    assert_eq!(err(&refused), "Unknown key blnk_ak_[hidden]\n");
    assert_eq!(refusing.saved(), "");
    assert!(computer.saved().contains(KEY));
}

/// MODEL-297, MODEL-302, OC-010
#[tokio::test(flavor = "multi_thread")]
async fn several_sign_ins_can_be_switched() {
    let computer = Computer::new("pro").await;
    computer.run(&["login", "--with-key"], &[], KEY);
    let second = computer.run(&["login", "--with-key", "--profile", "work"], &[], OTHER);
    assert!(out(&second).contains("uses this sign-in, \"work\", from now on"), "{}", out(&second));
    let list = out(&computer.run(&["auth", "list"], &[], ""));
    assert!(list.contains("  default  blnk_ak_…one1") && list.contains("* work  blnk_ak_…two2"), "{list}");

    computer.run(&["auth", "switch", "default"], &[], "");
    assert!(out(&computer.run(&["auth", "status"], &[], "")).contains("the saved sign-in \"default\""));
    let unknown = computer.run(&["auth", "switch", "nobody"], &[], "");
    assert_eq!(unknown.status.code(), Some(1));
    assert!(err(&unknown).contains("Saved sign-ins: default, work."), "{}", err(&unknown));

    let variable = out(&computer.run(&["auth", "status"], &[("BLINK_API_KEY", OTHER)], ""));
    assert!(
        variable.contains("BLINK_API_KEY. It overrides the different key from the saved sign-in \"default\""),
        "{variable}"
    );
}

/// MODEL-284
#[tokio::test(flavor = "multi_thread")]
async fn a_missing_plan_is_said_right_after_the_sign_in() {
    let computer = Computer::new("free").await;
    let login = computer.run(&["login", "--with-key"], &[], KEY);
    assert!(login.status.success());
    assert!(
        err(&login).contains(&format!("Choose a plan: {}/pricing", computer.service.url())),
        "{}",
        err(&login)
    );
}

/// MODEL-298
#[tokio::test(flavor = "multi_thread")]
async fn a_key_in_the_project_is_never_used() {
    let computer = Computer::new("pro").await;
    fs::write(computer.home.path().join(".env"), format!("BLINK_API_KEY={KEY}\n")).unwrap();
    assert_eq!(computer.run(&["auth", "status"], &[], "").status.code(), Some(3));
}

/// CC-944
#[tokio::test(flavor = "multi_thread")]
async fn a_company_can_name_its_workspaces() {
    let computer = Computer::new("pro").await;
    let company = tempfile::tempdir().unwrap();
    fs::write(company.path().join("managed.json"), r#"{"policy": {"allowedWorkspaces": ["wsp_company"]}}"#)
        .unwrap();
    let more = [("BLINKCODE_POLICY", company.path().to_str().unwrap())];
    let refused = computer.run(&["login", "--with-key"], &more, KEY);
    assert_eq!(refused.status.code(), Some(1));
    assert!(err(&refused).contains("the workspace wsp_1 is refused by your company"), "{}", err(&refused));
    assert_eq!(computer.saved(), "");
}

/// F-0002, MODEL-275, MODEL-276, TUI-198, TUI-139
#[tokio::test(flavor = "multi_thread")]
async fn over_ssh_the_address_of_the_last_page_is_pasted() {
    let computer = Computer::new("pro").await;
    let mut terminal = computer.terminal(&["login"], &[("SSH_CONNECTION", "10.0.0.1 1 10.0.0.2 22")]);
    let screen = terminal.wait_for("Paste here").unwrap();
    let address = screen.split_whitespace().find(|word| word.contains("/auth/cli?")).unwrap();
    let value = |name: &str| {
        let start = address.find(&format!("{name}=")).unwrap() + name.len() + 1;
        address[start..].split('&').next().unwrap().to_owned()
    };
    terminal.paste("not a key").unwrap();
    terminal.wait_for("Pasted, 9 characters").unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("That isn't a Blink key").unwrap();
    // A console of Windows turns a paste into keys, so there the line end would already send it.
    let end = if cfg!(windows) { "" } else { "\n" };
    let back = format!("http://localhost:{}/callback?code=c0de&state={}{end}", value("port"), value("state"));
    terminal.paste(&back).unwrap();
    terminal.wait_until("the paste to arrive", |screen| screen.matches("Pasted,").count() == 1).unwrap();
    terminal.press(Key::Enter).unwrap();
    assert_eq!(terminal.wait_for_exit().unwrap(), 0, "{}", terminal.screen());
    terminal.wait_for("Signed in to Acme as a@example.com.").unwrap();
    let raw = String::from_utf8(terminal.raw_output()).unwrap();
    assert!(!raw.contains("c0de") && !raw.contains(KEY), "a pasted secret is never on the screen");
    assert!(computer.saved().contains(KEY));
}

/// Until the terminal hides what is typed, nothing may ask for a key: somebody quick would paste it
/// onto the screen, where it stays in the scrollback.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn nothing_asks_for_a_key_before_it_is_hidden() {
    let computer = Computer::new("pro").await;
    let ssh = [("SSH_CONNECTION", "1 2 3 4")];
    for (arguments, words) in [
        (["login", "--no-browser"].as_slice(), "You can also paste a Blink key (blnk_ak_"),
        (&["login", "openrouter"], "Paste your openrouter key"),
    ] {
        let mut terminal = computer.terminal(arguments, &ssh);
        terminal.wait_for("Paste here").unwrap();
        let raw = String::from_utf8_lossy(&terminal.raw_output()).into_owned();
        // Said right after the echo is off, and before anything else of the field.
        let hidden = raw.find("\x1b[?2004h").unwrap();
        assert!(raw.find(words).is_some_and(|asked| hidden < asked), "{words}: {raw:?}");
        terminal.press(Key::Escape).unwrap();
        terminal.wait_for_exit().unwrap();
    }
}

/// F-0006
#[tokio::test(flavor = "multi_thread")]
async fn a_key_for_automation_is_shown_once_and_saved_nowhere() {
    let computer = Computer::new("pro").await;
    let limited = "blnk_oa_3333333333333333thr3";
    computer.service.route("/api/v1/ai/auth/keys", Reply::error(200, json!({"key": limited})));
    computer.run(&["login", "--with-key"], &[], KEY);
    let before = files(computer.home.path());
    let mut terminal = computer
        .terminal(&["auth", "token", "--limit", "5"], &[("SSH_CONNECTION", "10.0.0.1 1 10.0.0.2 22")]);
    let screen = terminal.wait_for("Paste here").unwrap();
    let address = screen.split_whitespace().find(|word| word.contains("/auth?")).unwrap();
    assert!(address.contains("limit=5"), "{address}");
    let after = |name: &str| address.split(name).nth(1).unwrap().split('&').next().unwrap();
    let port: String = after("localhost%3A").chars().take_while(char::is_ascii_digit).collect();
    let state = after("&state=");
    terminal.paste(&format!("http://localhost:{port}/callback?code=c0de&state={state}")).unwrap();
    terminal.wait_for("Pasted,").unwrap();
    terminal.press(Key::Enter).unwrap();
    assert_eq!(terminal.wait_for_exit().unwrap(), 0, "{}", terminal.screen());
    let screen = terminal.wait_for("won't be shown again or saved here").unwrap();
    assert_eq!(screen.matches(limited).count(), 1, "{screen}");
    assert_eq!(files(computer.home.path()), before, "no file changes");
    assert!(computer.saved().contains(KEY), "the sign-in is as it was");
}

/// Every file under a folder and what is in it.
fn files(folder: &std::path::Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut all = Vec::new();
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            all.extend(files(&path));
        } else {
            all.push((path.clone(), fs::read(&path).unwrap()));
        }
    }
    all.sort();
    all
}

/// MODEL-276
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn the_address_is_written_in_one_piece_in_a_narrow_terminal() {
    let computer = Computer::new("pro").await;
    let terminal = computer.terminal_of(&["login", "--no-browser"], &[], 60);
    terminal.wait_until("the prompt", |screen| screen.contains("Paste here")).unwrap();
    let raw = String::from_utf8(terminal.raw_output()).unwrap();
    let address = raw.lines().find(|line| line.contains("/auth/cli?")).unwrap();
    assert!(address.starts_with("http") && address.contains("code_challenge="), "{address:?}");
    assert!(address.trim_end().len() > 120 && !address.contains(['\u{1b}', ' ', '│']), "{address:?}");
}

/// MODEL-278
#[tokio::test(flavor = "multi_thread")]
async fn escape_cancels_at_any_time() {
    for key in [Key::Escape, Key::Ctrl('c')] {
        let computer = Computer::new("pro").await;
        let mut terminal = computer.terminal(&["login", "--no-browser"], &[]);
        terminal.wait_for("Paste here").unwrap();
        terminal.press(key).unwrap();
        assert_eq!(terminal.wait_for_exit().unwrap(), 1);
        terminal.wait_for("Canceled. Nothing changed.").unwrap();
        assert_eq!(computer.saved(), "");
    }
}

/// MODEL-277, MODEL-280
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn the_browser_opens_and_comes_back() {
    use std::os::unix::fs::PermissionsExt;
    let computer = Computer::new("pro").await;
    let browser = computer.home.path().join("browser");
    // Prints and fails like a real one, and must not disturb the screen.
    let script = r#"#!/bin/sh
echo "GTK WARNING: noise"; echo "more noise" >&2
port=$(echo "$1" | sed 's/.*port=\([0-9]*\).*/\1/'); state=$(echo "$1" | sed 's/.*state=\([^&]*\).*/\1/')
env > "$0.env"
exec /usr/bin/env python3 -I -c "import urllib.request; urllib.request.urlopen('http://localhost:$port/callback?code=c&state=$state').read()"
"#;
    fs::write(&browser, script).unwrap();
    fs::set_permissions(&browser, fs::Permissions::from_mode(0o755)).unwrap();
    let path = std::env::var("PATH").unwrap();
    let more = [("BROWSER", browser.to_str().unwrap()), ("PATH", &path), ("BLINK_API_KEY", OTHER)];
    let mut terminal = computer.terminal(&["login"], &more);
    if std::path::Path::new("/.dockerenv").exists() {
        // In a container no browser is opened, which `Place` decides.
        assert!(std::env::var_os("CI").is_none(), "CI runs in a container, and this test needs a machine");
        return;
    }
    assert_eq!(terminal.wait_for_exit().unwrap(), 0, "{}", terminal.screen());
    let screen = terminal.wait_for("Signed in to Acme").unwrap();
    assert!(!screen.contains("noise") && screen.contains("BLINK_API_KEY is set and wins"), "{screen}");
    let seen = fs::read_to_string(browser.with_extension("env")).unwrap();
    assert!(!seen.contains("BLINK_API_KEY"), "other programs never get the key");
}

/// CC-956, OC-054
#[tokio::test(flavor = "multi_thread")]
async fn the_key_of_another_provider_is_kept_where_the_person_says() {
    let computer = Computer::new("pro").await;
    computer.has_openai_nowhere();
    let file = computer.home.path().join("data/provider-keys.json");
    let saved = computer.run(&["login", "openai", "--with-key", "--save-in-file"], &[], "sk-one\n");
    assert!(saved.status.success(), "{}", err(&saved));
    assert_eq!(out(&saved), "Saved your openai key in a file only you can read\n");
    assert!(fs::read_to_string(&file).unwrap().contains("sk-one"));
    let set = computer.run(
        &["login", "openai", "--with-key", "--save-in-file"],
        &[("OPENAI_API_KEY", "x")],
        "sk-two",
    );
    assert!(err(&set).contains("OPENAI_API_KEY overrides the saved key"), "{}", err(&set));
    let two = computer.run(&["login", "openai", "--with-key", "--save-in-file"], &[], "two words");
    assert_eq!(two.status.code(), Some(1));
    assert_eq!(err(&two), "Keys can't contain spaces. Copy the key again.\n");
    assert!(fs::read_to_string(&file).unwrap().contains("sk-two"), "a bad paste changes nothing");
    let forgotten = computer.run(&["logout", "openai"], &[], "");
    assert!(out(&forgotten).starts_with("Removed your saved openai key."), "{}", err(&forgotten));
    assert!(!fs::read_to_string(&file).unwrap().contains("sk-two"));
    assert!(computer.service.requests().is_empty(), "the service never hears of it");
    assert_eq!(computer.saved(), "", "and the shared file never holds it");
}

/// MODEL-295
#[tokio::test(flavor = "multi_thread")]
async fn without_a_keychain_the_other_ways_are_named() {
    let computer = Computer::new("pro").await;
    computer.has_openai_nowhere();
    let refused = computer.run(&["login", "openai", "--with-key"], &[], "sk-one");
    assert_eq!(refused.status.code(), Some(1));
    assert!(err(&refused).contains("blinkcode login openai --save-in-file"), "{}", err(&refused));
    assert!(!computer.home.path().join("data/provider-keys.json").exists(), "never in a file by itself");
}

/// F-0574, F-0001: from an empty home folder to the prompt with a pasted key and Enter. The next
/// start asks nothing.
#[tokio::test(flavor = "multi_thread")]
async fn the_first_start_signs_in_and_opens_the_screen() {
    let computer = Computer::new("pro").await;
    let ssh = [("SSH_CONNECTION", "1 2 3 4"), ("TERM", "xterm-256color")];
    let mut first = computer.terminal_of(&[], &ssh, 110);
    first.wait_for("How do you want to connect?").unwrap();
    first.wait_for("paste a key").unwrap();
    first.paste(KEY).unwrap();
    first.wait_for(&format!("{} characters, not shown", KEY.len())).unwrap();
    first.press(Key::Enter).unwrap();
    let screen = first.wait_until("an empty prompt", is_idle).unwrap();
    let raw = String::from_utf8_lossy(&first.raw_output()).into_owned();
    assert!(!raw.contains(KEY), "pasted at the first word that asks for it, and not shown even so");
    assert!(!screen.contains("Sign in"), "{screen}");
    for _ in 0..2 {
        first.press(Key::Ctrl('d')).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    assert_eq!(first.wait_for_exit().unwrap(), 0);

    let second = computer.terminal_of(&[], &ssh, 110);
    second.wait_until("an empty prompt", is_idle).unwrap();
    assert!(!String::from_utf8_lossy(&second.raw_output()).contains("Welcome to Blink Code."));
}
