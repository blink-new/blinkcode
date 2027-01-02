//! `blinkcode doctor` on computers with something wrong.

#![allow(clippy::unwrap_used, reason = "a test that can't start its program should fail")]

mod support;

use std::{collections::BTreeMap, path::Path};

use blinkcode_testkit::Reply;
use serde_json::{Value, json};
use support::*;

/// Every file under a folder, with its content and the time of its last change.
fn state(folder: &Path) -> BTreeMap<std::path::PathBuf, (Vec<u8>, std::time::SystemTime)> {
    let mut all = BTreeMap::new();
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            all.extend(state(&path));
        } else {
            let changed = path.metadata().unwrap().modified().unwrap();
            all.insert(path.clone(), (std::fs::read(&path).unwrap(), changed));
        }
    }
    all
}

async fn stage(plan: &str) -> Stage {
    let stage = Stage::new([]).await;
    let key = json!({"data": {"plan": plan, "is_free_tier": plan == "free"}});
    stage.model.route("/api/v1/ai/key", Reply::json(key));
    stage
        .model
        .route("/api/v1/ai/credits", Reply::json(json!({"data": {"remaining": 5, "plan_credits": 1}})));
    let workspace = json!({"balance": {"workspace": {"id": "wsp_1", "name": "Acme"}}});
    stage.model.route("/api/usage/summary", Reply::json(workspace));
    stage
}

fn says(ended: &Ended, state: &str, part: &str, words: &str) -> bool {
    ended.stdout.lines().any(|line| line.starts_with(state) && line.contains(part) && line.contains(words))
}

/// F-0074
#[tokio::test]
async fn a_healthy_computer_has_no_problem_and_no_file_changes() {
    let stage = stage("pro").await;
    stage.write("a.txt", "one");
    let before = (state(stage.home.path()), state(stage.project.path()));
    let ended = stage.run(&["doctor"]).await;
    assert_eq!(ended.code, Some(0), "{}{}", ended.stdout, ended.stderr);
    assert!(says(&ended, "ok", "account", "Acme, plan pro"), "{}", ended.stdout);
    assert!(says(&ended, "ok", "sign-in", "BLINK_API_KEY"), "{}", ended.stdout);
    let (state_of_it, words) =
        if cfg!(windows) { ("note", "no sandbox on Windows") } else { ("ok", "Commands run in the sandbox") };
    assert!(says(&ended, state_of_it, "sandbox", words), "{}", ended.stdout);
    assert!(!ended.stdout.contains("PROBLEM"));
    assert_eq!((state(stage.home.path()), state(stage.project.path())), before);
}

/// F-0074
#[tokio::test]
async fn each_thing_that_is_wrong_is_named_with_its_place() {
    let stage = stage("free").await;
    let settings = stage.home.path().join("blinkcode/settings.json");
    std::fs::create_dir_all(settings.parent().unwrap()).unwrap();
    std::fs::write(&settings, "{\n  \"model\": \"test/model\",\n  \"efort\": \"high\",\n  \"permissions\": {\n    \"deny\": [\"Bash(rm\"]\n  }\n}\n").unwrap();
    let before = state(stage.home.path());
    let run = async |json: bool, proxy: &str| {
        let mut command = stage.command(if json { &["doctor", "--json"] } else { &["doctor"] });
        command.env("HTTPS_PROXY", proxy);
        stage.end(command, None).await
    };
    let ended = run(false, "http://me:hunter2@[bad").await;
    assert_eq!(ended.code, Some(1), "{}", ended.stdout);
    assert!(says(&ended, "PROBLEM", "settings", "settings.json:3"), "{}", ended.stdout);
    assert!(says(&ended, "PROBLEM", "settings", "settings.json:5"), "a rule: {}", ended.stdout);
    assert!(says(&ended, "PROBLEM", "network", "HTTPS_PROXY"), "{}", ended.stdout);
    assert!(says(&ended, "PROBLEM", "account", "/pricing"), "a plan is missing: {}", ended.stdout);
    assert!(!ended.stdout.contains("hunter2") && !ended.stdout.contains(KEY));

    // An address that is right, and nobody is there.
    let nobody = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
    let ended = run(true, &format!("http://me:hunter2@{nobody}")).await;
    let all: Value = serde_json::from_str(&ended.stdout).unwrap();
    assert_eq!(all["ok"], false);
    let network = all["findings"].as_array().unwrap().iter().find(|one| one["part"] == "network").unwrap();
    let words = network["message"].as_str().unwrap();
    assert!(words.contains("HTTPS_PROXY") && words.contains(&nobody.to_string()), "{words}");
    assert!(!ended.stdout.contains("hunter2") && !ended.stdout.contains(KEY));
    assert_eq!(state(stage.home.path()), before);
}

#[tokio::test]
async fn an_excluded_command_without_a_star_is_said_to_be_alone() {
    let stage = stage("pro").await;
    let settings = stage.home.path().join("blinkcode/settings.json");
    std::fs::create_dir_all(settings.parent().unwrap()).unwrap();
    let excluded = json!({"sandbox": {"excludedCommands": ["docker", "npm run e2e", "podman *", "git:*"]}});
    std::fs::write(&settings, excluded.to_string()).unwrap();
    let ended = stage.run(&["doctor"]).await;
    assert_eq!(ended.code, Some(0), "{}{}", ended.stdout, ended.stderr);
    for words in [
        "`docker` is only that word alone. For all of its commands write `docker *`.",
        "`npm run e2e` is only that line alone. For all of its commands write `npm run e2e *`.",
    ] {
        assert!(says(&ended, "note", "settings", words), "{words}: {}", ended.stdout);
    }
    assert_eq!(ended.stdout.matches("sandbox.excludedCommands").count(), 2, "{}", ended.stdout);
}

/// Who refuses files and has no sandbox thinks that no program opens them.
#[tokio::test]
async fn how_far_a_refusal_reaches_without_the_sandbox_is_said() {
    let stage = stage("pro").await;
    let settings = stage.home.path().join("blinkcode/settings.json");
    std::fs::create_dir_all(settings.parent().unwrap()).unwrap();
    for (deny, enabled, is_said) in [
        ("Read(~/keys/**)", false, true),
        ("Read(~/keys/**)", true, cfg!(windows)),
        ("WebFetch(domain:evil.test)", false, true),
        ("WebFetch", false, false),
    ] {
        let text = json!({"permissions": {"deny": [deny]}, "sandbox": {"enabled": enabled}});
        std::fs::write(&settings, text.to_string()).unwrap();
        let ended = stage.run(&["doctor"]).await;
        let words = "and not for what a program or a script";
        assert_eq!(says(&ended, "note", "sandbox", words), is_said, "{deny} {enabled}: {}", ended.stdout);
    }
}

/// A folder made with `sudo` is like this for everybody else.
#[cfg(unix)]
#[tokio::test]
async fn a_folder_that_cannot_be_written_is_named() {
    use std::os::unix::fs::PermissionsExt;
    let stage = stage("pro").await;
    let folder = stage.home.path().join("blinkcode");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o555)).unwrap();
    let ended = stage.run(&["doctor"]).await;
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(ended.code, Some(1), "{}", ended.stdout);
    assert!(says(&ended, "PROBLEM", "folders", "Check your write permissions"), "{}", ended.stdout);
}

#[tokio::test]
async fn it_works_when_nobody_is_signed_in_and_nothing_can_be_reached() {
    let stage = Stage::new([]).await;
    let mut signed_out = stage.command(&["doctor"]);
    signed_out.env_remove("BLINK_API_KEY");
    let ended = stage.end(signed_out, None).await;
    assert_eq!(ended.code, Some(1));
    assert!(says(&ended, "PROBLEM", "sign-in", "blinkcode login"), "{}", ended.stdout);

    let nobody = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
    let mut offline = stage.command(&["doctor"]);
    offline
        .env("BLINK_APIS_URL", format!("http://{nobody}"))
        .env("BLINK_APP_URL", format!("http://{nobody}"));
    let ended = stage.end(offline, None).await;
    assert_eq!(ended.code, Some(1));
    assert!(says(&ended, "PROBLEM", "network", &nobody.to_string()), "{}", ended.stdout);
}
