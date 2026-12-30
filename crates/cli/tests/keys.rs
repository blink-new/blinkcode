//! Whose key is used, where it is kept, and who gets to see it: `docs/parity/account.md`.

#![allow(clippy::unwrap_used, reason = "a test that can't start its program should fail")]

mod support;

use std::path::{Path, PathBuf};

use blinkcode_testkit::{FakeModel, Reply};
use serde_json::{Value, json};
use support::*;

/// An account service that knows the key of the stage.
fn with_account(stage: &Stage) {
    let key = json!({"data": {"plan": "pro", "is_free_tier": false, "usage_monthly": 1.2}});
    stage.model.route("/api/v1/ai/key", Reply::json(key));
    stage
        .model
        .route("/api/v1/ai/credits", Reply::json(json!({"data": {"remaining": 21.8, "plan_credits": 74.5}})));
    let workspace = json!({"balance": {"workspace": {"id": "wsp_1", "name": "Acme"}}});
    stage.model.route("/api/usage/summary", Reply::json(workspace));
}

/// Every file under a folder that holds this text.
fn holding(folder: &Path, text: &str) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(folder) else { return Vec::new() };
    let paths = entries.map(|entry| entry.unwrap().path());
    let of = |path: PathBuf| match path.is_dir() {
        true => holding(&path, text),
        false => {
            let bytes = std::fs::read(&path).unwrap();
            if bytes.windows(text.len()).any(|part| part == text.as_bytes()) {
                vec![path]
            } else {
                Vec::new()
            }
        }
    };
    paths.flat_map(of).collect()
}

/// F-0004
#[tokio::test]
async fn status_says_who_is_signed_in_and_with_which_key() {
    let stage = Stage::new([]).await;
    with_account(&stage);
    let ended = stage.run(&["auth", "status"]).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    for said in ["BLINK_API_KEY", "Workspace: Acme", "Plan: pro", "blnk_ak_…"] {
        assert!(ended.stdout.contains(said), "{said}: {}", ended.stdout);
    }
    let json: Value = serde_json::from_str(&stage.run(&["auth", "status", "--json"]).await.stdout).unwrap();
    assert_eq!((&json["signed_in"], &json["source"]), (&json!(true), &json!("BLINK_API_KEY")));
    assert!(!ended.stdout.contains(KEY) && !json.to_string().contains(KEY));

    let mut signed_out = stage.command(&["auth", "status"]);
    signed_out.env_remove("BLINK_API_KEY");
    let ended = stage.end(signed_out, None).await;
    assert_eq!((ended.code, ended.stdout.as_str()), (Some(3), ""));
    assert!(ended.stderr.contains("Run `blinkcode login`"), "{}", ended.stderr);
}

/// F-0008: a file that nobody else can read, and only when the person asked for a file.
#[cfg(unix)]
#[tokio::test]
async fn a_key_in_a_file_is_for_its_owner_only() {
    use std::os::unix::fs::PermissionsExt;
    let stage = Stage::new([]).await;
    with_account(&stage);
    assert_eq!(stage.run_with_stdin(&["login", "--with-key"], KEY).await.code, Some(0));
    assert_eq!(
        stage.run_with_stdin(&["login", "openai", "--with-key", "--in-file"], "sk-one").await.code,
        Some(0)
    );
    let kept = [holding(stage.home.path(), KEY), holding(stage.home.path(), "sk-one")].concat();
    assert_eq!(kept.len(), 2, "{kept:?}");
    for file in kept {
        assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600, "{file:?}");
    }
}

/// F-0008: the real keychain, on the machines of CI that have one. Never on a person's computer.
#[cfg(any(target_os = "macos", windows))]
#[tokio::test]
async fn with_a_keychain_no_file_holds_the_key() {
    if std::env::var_os("GITHUB_ACTIONS").is_none() {
        return;
    }
    let (stage, other) = (Stage::new([]).await, FakeModel::start([Reply::text("ok")]).await.unwrap());
    let secret = format!("sk-{}-{}", std::process::id(), "kept-by-the-system");
    keep_address(&stage, &openai(&other));
    let saved = stage.end(at_home(&stage, &["login", "openai", "--with-key"]), Some(&secret)).await;
    assert!(saved.stdout.contains("in the system keychain"), "{}", saved.stderr);
    let ask = async || stage.end(at_home(&stage, &openai(&other)), None).await;
    let used = ask().await;
    let forgotten = stage.end(at_home(&stage, &["logout", "openai"]), None).await;
    let after = ask().await;
    assert_eq!((used.code, forgotten.code, after.code), (Some(0), Some(0), Some(3)), "{}", used.stderr);
    assert_eq!(other.requests()[0].header("authorization"), Some(format!("Bearer {secret}").as_str()));
    assert_eq!(holding(stage.home.path(), &secret), Vec::<PathBuf>::new());
}

/// A keychain belongs to the real home. Everything else stays in the stage.
#[cfg(any(target_os = "macos", windows))]
fn at_home(stage: &Stage, args: &[impl AsRef<str>]) -> tokio::process::Command {
    let args: Vec<&str> = args.iter().map(AsRef::as_ref).collect();
    let mut command = stage.command(&args);
    for name in ["HOME", "USERPROFILE", "LOCALAPPDATA", "APPDATA"] {
        if let Some(value) = std::env::var_os(name) {
            command.env(name, value);
        }
    }
    command.env("BLINKCODE_HOME", stage.home.path().join("blinkcode"));
    command
}

/// A run with a model of OpenAI, whose address is this server.
fn openai(server: &FakeModel) -> Vec<String> {
    // Asked for in the background, so it must not take the answer.
    server.route("/v1/models", Reply::json(json!({"data": [{"id": "gpt-x"}]})));
    let provider =
        json!({"providers": {"openai": {"baseUrl": format!("{}/v1", server.url()), "protocol": "chat"}}});
    ["-p", "go", "--model", "openai:test", "--settings", &provider.to_string()].map(str::to_owned).into()
}

/// The address comes first: a key is saved for the one the provider has.
fn keep_address(stage: &Stage, args: &[String]) {
    let folder = stage.home.path().join("blinkcode");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("settings.json"), args.last().unwrap()).unwrap();
}

/// F-0011: two keys side by side, and each goes to its own address and to no other.
#[tokio::test]
async fn the_key_of_a_second_provider_reaches_only_that_provider() {
    let stage = Stage::new([Reply::text("from Blink")]).await;
    let other = FakeModel::start([Reply::text("from the other")]).await.unwrap();
    let args = openai(&other);
    keep_address(&stage, &args);
    let saved = stage.run_with_stdin(&["login", "openai", "--with-key", "--in-file"], "sk-second\n").await;
    assert_eq!(saved.code, Some(0), "{}", saved.stderr);
    let ended = stage.run(&args.iter().map(String::as_str).collect::<Vec<_>>()).await;
    assert_eq!((ended.code, ended.stdout.as_str()), (Some(0), "from the other\n"), "{}", ended.stderr);
    assert_eq!(stage.run(&["-p", "go"]).await.stdout, "from Blink\n");

    let sent = |server: &FakeModel, key: &str| {
        let holds = |request: &blinkcode_testkit::RecordedRequest| {
            request.headers.iter().any(|(_, value)| value.contains(key))
                || request.body.to_string().contains(key)
        };
        server.requests().iter().filter(|request| holds(request)).count()
    };
    assert_eq!((sent(&other, "sk-second"), sent(&other, KEY)), (other.requests().len(), 0));
    assert_eq!((sent(&stage.model, "sk-second"), sent(&stage.model, KEY) > 0), (0, true));
}

/// F-0013
#[tokio::test]
async fn usage_shows_the_numbers_of_the_account_service() {
    let stage = Stage::new([]).await;
    let key = json!({"data": {"plan": "pro", "is_free_tier": false, "limit": 50, "limit_remaining": 12.5,
        "limit_resets_at": "2027-01-01T00:00:00Z", "usage_daily": 0.25, "usage_weekly": 3, "usage_monthly": 37.5}});
    stage.model.route("/api/v1/ai/key", Reply::json(key));
    let credits = json!({"data": {"remaining": 21.8, "plan_credits": 74.5}});
    stage.model.route("/api/v1/ai/credits", Reply::json(credits));
    let workspace = json!({"balance": {"workspace": {"id": "wsp_1", "name": "Acme"}}});
    stage.model.route("/api/usage/summary", Reply::json(workspace));

    let ended = stage.run(&["usage", "--json"]).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    let all: Value = serde_json::from_str(&ended.stdout).unwrap();
    let wanted = json!({"plan": "pro", "balance_usd": 21.8, "plan_credits": 74.5, "limit_usd": 50.0,
        "limit_remaining_usd": 12.5, "limit_resets_at": "2027-01-01T00:00:00Z", "spent_today_usd": 0.25,
        "spent_this_week_usd": 3.0, "spent_this_month_usd": 37.5});
    for (name, value) in wanted.as_object().unwrap() {
        assert_eq!(&all[name], value, "{name}");
    }
    let text = stage.run(&["usage"]).await.stdout;
    for words in ["Plan: pro", "$21.80", "$12.50 left of $50.00", "2027-01-01", "$37.50 this month"] {
        assert!(text.contains(words), "{words} is missing: {text}");
    }
}

#[tokio::test]
async fn usage_without_a_network_says_so() {
    let stage = Stage::new([]).await;
    let nobody = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
    let mut command = stage.command(&["usage"]);
    command
        .env("BLINK_APIS_URL", format!("http://{nobody}"))
        .env("BLINK_APP_URL", format!("http://{nobody}"));
    let ended = stage.end(command, None).await;
    assert_eq!(ended.code, Some(7), "{}", ended.stdout);
    assert!(ended.stderr.contains(&nobody.to_string()), "{}", ended.stderr);
}

/// Which key pays, for each pair of places that hold one: the request carries it, and the first
/// event and `auth status` name its place.
///
/// F-0007: `--profile` counts for one run, and switching for every start after it.
#[tokio::test]
async fn one_order_decides_which_key_is_used() {
    let keys =
        ["blnk_ak_1111111111111111var1", "blnk_ak_2222222222222222std2", "blnk_ak_3333333333333333wrk3"];
    let [variable, usual, work] = keys;
    let stage = Stage::new([]).await;
    with_account(&stage);
    for (key, name) in [(work, "work"), (usual, "default")] {
        let mut login = stage.command(&["login", "--with-key", "--profile", name]);
        login.env_remove("BLINK_API_KEY");
        assert_eq!(stage.end(login, Some(key)).await.code, Some(0));
    }
    // Whether the variable is set, what was switched to, and what the command line says.
    let table = [
        (true, "default", None, variable, "BLINK_API_KEY"),
        (true, "work", None, variable, "BLINK_API_KEY"),
        (true, "default", Some("work"), variable, "BLINK_API_KEY"),
        (false, "default", Some("work"), work, "the saved sign-in \"work\""),
        (false, "default", None, usual, "the saved sign-in \"default\""),
        (false, "work", None, work, "the saved sign-in \"work\""),
        (false, "work", Some("default"), usual, "the saved sign-in \"default\""),
        (false, "work", None, work, "the saved sign-in \"work\""),
    ];
    let mut switched_to = "";
    for row @ (is_set, active, named, wanted, place) in table {
        if active != switched_to {
            assert_eq!(stage.run(&["auth", "switch", active]).await.code, Some(0));
            switched_to = active;
        }
        let run = async |args: &[&str]| {
            let mut command = stage.command(args);
            command.args(named.iter().flat_map(|name| ["--profile", name]));
            match is_set {
                true => command.env("BLINK_API_KEY", variable),
                false => command.env_remove("BLINK_API_KEY"),
            };
            stage.end(command, None).await
        };
        stage.model.push(Reply::text("ok"));
        let ended = run(&["-p", "go", "--output-format", "stream-json"]).await;
        assert_eq!(ended.code, Some(0), "{row:?}: {}", ended.stderr);
        assert_eq!(ended.lines()[0]["key_source"], place, "{row:?}");
        let requests = stage.model.requests();
        let asked = requests.iter().rfind(|request| request.path.ends_with("/chat/completions")).unwrap();
        assert_eq!(asked.header("authorization"), Some(format!("Bearer {wanted}").as_str()), "{row:?}");
        let status = run(&["auth", "status"]).await.stdout;
        assert!(status.contains(&wanted[wanted.len() - 4..]), "{row:?}: {status}");
    }
}
