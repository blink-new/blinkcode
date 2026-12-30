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
    let saved = stage.run_with_stdin(&["login", "openai", "--with-key"], &secret).await;
    assert!(saved.stdout.contains("in the system keychain"), "{}", saved.stderr);
    let used = ask_openai(&stage, &other).await;
    let forgotten = stage.run(&["logout", "openai"]).await;
    let after = ask_openai(&stage, &other).await;
    assert_eq!((used.code, forgotten.code, after.code), (Some(0), Some(0), Some(3)), "{}", used.stderr);
    assert_eq!(other.requests()[0].header("authorization"), Some(format!("Bearer {secret}").as_str()));
    assert_eq!(holding(stage.home.path(), &secret), Vec::<PathBuf>::new());
}

async fn ask_openai(stage: &Stage, server: &FakeModel) -> Ended {
    let provider =
        json!({"providers": {"openai": {"baseUrl": format!("{}/v1", server.url()), "protocol": "chat"}}});
    stage.run(&["-p", "go", "--model", "openai:test", "--settings", &provider.to_string()]).await
}

/// F-0011: two keys side by side, and each goes to its own address and to no other.
#[tokio::test]
async fn the_key_of_a_second_provider_reaches_only_that_provider() {
    let stage = Stage::new([Reply::text("from Blink")]).await;
    let other = FakeModel::start([Reply::text("from the other")]).await.unwrap();
    // Asked for in the background, so it must not take the answer.
    other.route("/v1/models", Reply::json(json!({"data": [{"id": "gpt-x"}]})));
    let saved = stage.run_with_stdin(&["login", "openai", "--with-key", "--in-file"], "sk-second\n").await;
    assert_eq!(saved.code, Some(0), "{}", saved.stderr);
    let ended = ask_openai(&stage, &other).await;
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
