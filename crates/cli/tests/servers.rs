//! `blinkcode mcp`, as a person types it, with real servers.
#![allow(clippy::unwrap_used, reason = "a test may panic")]

mod support;

#[path = "../../mcp/tests/support/office.rs"]
#[allow(dead_code, reason = "shared with the tests of the crate")]
mod office;
#[path = "../../mcp/tests/support/web.rs"]
#[allow(dead_code, reason = "shared with the tests of the crate")]
mod web;

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};

use blinkcode_testkit::Reply;
use office::{Manners, Office};
use serde_json::{Value, json};
use support::*;
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader, Lines},
    net::TcpStream,
    process::{Child, ChildStderr, Command},
};
use url::Url;

async fn servers(stage: &Stage) -> Vec<Value> {
    let listed = stage.run(&["mcp", "list", "--json"]).await;
    assert_eq!(listed.code, Some(0), "{}", listed.stderr);
    serde_json::from_str(&listed.stdout).unwrap()
}

async fn done(stage: &Stage, args: &[&str]) -> Ended {
    let ended = stage.run(args).await;
    assert_eq!(ended.code, Some(0), "{args:?}: {}{}", ended.stdout, ended.stderr);
    ended
}

/// Without the `--` it was a guess where the command begins, so it is said, and no key with it.
#[tokio::test]
async fn a_guessed_command_is_shown() {
    let stage = Stage::new([]).await;
    let key = ["--api-key", "hunter2arg"];
    let add = |name: &'static str, rest: &[&'static str]| [&["mcp", "add", name][..], rest].concat();
    let guessed = done(&stage, &[add("think", &["npx", "-y", "server"]), key.to_vec()].concat()).await;
    let line = guessed.stdout.lines().find(|line| line.starts_with("Runs: ")).expect(&guessed.stdout);
    assert!(
        line.starts_with("Runs: npx -y server --api-key ") && !guessed.stdout.contains("hunter2"),
        "{line}"
    );
    for clear in [add("files", &["--", "npx", "-y", "server"]), add("web", &["https://example.com/mcp"])] {
        let ended = done(&stage, &clear).await;
        assert!(!ended.stdout.contains("Runs: "), "{}", ended.stdout);
    }
}

/// F-0333
#[tokio::test]
async fn a_server_is_added_looked_at_and_removed() {
    let stage = Stage::new([]).await;
    assert!(done(&stage, &["mcp", "list"]).await.stdout.contains("There are no MCP servers"));

    let mut add = stage.command(&["mcp", "add", "files", "-e", "TOKEN=${FILES_TOKEN}", "--"]);
    add.args([&test_server(), "good"]).env("FILES_TOKEN", "a-value-nobody-may-see");
    let added = stage.end(add, None).await;
    assert_eq!(added.code, Some(0), "{}", added.stderr);
    assert!(added.stdout.contains("settings.local.json"), "yours, in this project: {}", added.stdout);

    // It is asked about nowhere: the person has just typed it.
    let mut list = stage.command(&["mcp", "list", "--json"]);
    list.env("FILES_TOKEN", "a-value-nobody-may-see");
    let listed = stage.end(list, None).await;
    let all: Vec<Value> = serde_json::from_str(&listed.stdout).unwrap();
    assert_eq!((all.len(), &all[0]["name"], &all[0]["state"]), (1, &json!("files"), &json!("connected")));
    let tools: Vec<&str> =
        all[0]["tools"].as_array().unwrap().iter().filter_map(|tool| tool["name"].as_str()).collect();
    assert!(tools.contains(&"mcp__files__echo"), "{tools:?}");

    let mut get = stage.command(&["mcp", "get", "files"]);
    get.env("FILES_TOKEN", "a-value-nobody-may-see");
    let shown = stage.end(get, None).await;
    assert!(shown.stdout.contains("Variables: TOKEN=${FILES_TOKEN}"), "{}", shown.stdout);
    assert!(!format!("{}{}", listed.stdout, shown.stdout).contains("nobody-may-see"));

    // Without the variable it can't start, and that is said by name.
    let without = stage.run(&["mcp", "get", "files"]).await;
    assert_eq!(without.code, Some(1));
    assert!(without.stdout.contains("FILES_TOKEN"), "{}", without.stdout);

    done(&stage, &["mcp", "remove", "files"]).await;
    assert!(servers(&stage).await.is_empty());
    let gone = stage.run(&["mcp", "remove", "files"]).await;
    assert_eq!((gone.code, gone.stdout.as_str()), (Some(2), ""));
}

/// F-0325
#[tokio::test]
async fn the_closest_of_three_servers_with_one_name_is_used() {
    let stage = Stage::new([]).await;
    for scope in ["user", "project", "local"] {
        let entry = json!({"command": test_server(), "args": ["good", scope]}).to_string();
        done(&stage, &["mcp", "add-json", "--scope", scope, "one", &entry]).await;
        let twice = stage.run(&["mcp", "add-json", "--scope", scope, "one", &entry]).await;
        assert_eq!(twice.code, Some(2), "never overwritten: {}", twice.stdout);
    }
    for (scope, others) in [("local", 2), ("project", 1), ("user", 0)] {
        let all = servers(&stage).await;
        assert_eq!(
            (all.len(), all[0]["scope"].as_str(), all[0]["state"].as_str()),
            (1, Some(scope), Some("connected"))
        );
        assert!(all[0]["target"].as_str().unwrap().ends_with(scope), "{}", all[0]);
        assert_eq!(all[0]["not_used"].as_array().unwrap().len(), others);
        let list = done(&stage, &["mcp", "list"]).await.stdout;
        assert_eq!(list.matches("Overridden server definition").count(), others, "{list}");
        if others > 0 {
            let which = stage.run(&["mcp", "remove", "one"]).await;
            assert_eq!(which.code, Some(2), "which of them is asked: {}", which.stdout);
        }
        done(&stage, &["mcp", "remove", "one", "--scope", scope]).await;
    }
    assert!(servers(&stage).await.is_empty());
}

/// What a project brings along is listed, and nothing of it runs before the yes.
#[tokio::test]
async fn a_server_of_the_project_waits() {
    let stage = Stage::new([]).await;
    let log = stage.home.path().join("log");
    let entry = json!({"command": test_server(), "args": ["good"], "env": {"LOG": log}});
    stage.write(".mcp.json", &json!({"mcpServers": {"team": entry}}).to_string());
    let all = servers(&stage).await;
    assert_eq!((all.len(), all[0]["state"].as_str()), (1, Some("held_back")), "{all:?}");
    assert!(all[0]["target"].as_str().unwrap().contains("mcp_test_server"), "what it would run is shown");
    assert!(done(&stage, &["mcp", "get", "team"]).await.stdout.contains("off until you trust it"));
    let reset = done(&stage, &["mcp", "reset"]).await;
    assert_eq!(
        reset.stdout.trim(),
        "This project is no longer trusted. Its settings, commands, skills, agents, hooks and servers are off until you trust it again."
    );
    assert!(!log.exists(), "it never started");
    let removed = stage.run(&["mcp", "remove", "team"]).await;
    assert_eq!(removed.code, Some(2));
    assert!(removed.stderr.contains(".mcp.json"), "that file isn't ours: {}", removed.stderr);
}

#[tokio::test]
async fn a_bad_server_says_what_is_wrong_and_a_key_isnt_shared() {
    let stage = Stage::new([]).await;
    let server = test_server();
    done(&stage, &["mcp", "add", "bad", "--", &server, "crash"]).await;
    done(&stage, &["mcp", "add", "good", "--", &server, "good"]).await;
    let all = servers(&stage).await;
    assert_eq!((all[0]["state"].as_str(), all[1]["state"].as_str()), (Some("failed"), Some("connected")));
    let bad = stage.run(&["mcp", "get", "bad"]).await;
    assert_eq!(bad.code, Some(1));
    assert!(bad.stdout.contains("Recent output:") && bad.stdout.contains("no config file"), "{}", bad.stdout);

    let header = "Authorization: Bearer sk-ant-api03-aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    let add = ["mcp", "add", "--scope", "project", "docs", "https://example.com/mcp", "-H", header];
    let refused = stage.run(&add).await;
    assert_ne!(refused.code, Some(0));
    assert!(refused.stderr.contains("shared with everyone"), "{}", refused.stderr);
}

/// Every file under these folders that holds one of the words.
fn files_with(folders: &[&Path], words: &[&str]) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut waiting: Vec<PathBuf> = folders.iter().map(|folder| folder.to_path_buf()).collect();
    while let Some(folder) = waiting.pop() {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = entry.path();
            if entry.file_type().unwrap().is_dir() {
                waiting.push(path);
            } else if let Ok(bytes) = std::fs::read(&path) {
                let text = String::from_utf8_lossy(&bytes);
                if words.iter().any(|word| text.contains(word)) {
                    found.push(path);
                }
            }
        }
    }
    found
}

/// A server with an address that remembers what it was asked.
async fn web_server() -> web::Web {
    web::Web::new(|request| match request.json()["method"].as_str() {
        Some("initialize") => web::Reply::Json(json!({"jsonrpc": "2.0", "id": request.json()["id"], "result": {
            "protocolVersion": "2025-06-18", "capabilities": {}, "serverInfo": {"name": "web", "version": "1"}}})),
        Some(_) if request.json()["id"].is_null() => web::status(202),
        Some("tools/list") => web::Reply::Json(json!({"jsonrpc": "2.0", "id": request.json()["id"], "result": {"tools": []}})),
        Some(_) => web::Reply::Json(json!({"jsonrpc": "2.0", "id": request.json()["id"],
            "error": {"code": -32601, "message": "unknown"}})),
        None => web::status(405),
    })
    .await
}

const KEYS: [&str; 6] =
    ["hunter2header", "hunter2query", "hunter2env", "hunter2arg", "hunter2json", "hunter2old"];

/// No key a person types for a server stays in a file others can read, and each server still
/// gets its own.
#[tokio::test]
async fn a_key_goes_to_the_keychain_and_to_its_server() {
    for keychain in [Keychain::None, Keychain::stand_in()] {
        let stage = Stage::new([]).await;
        keys_are_kept(&stage, &keychain).await;
    }
}

/// The same with the keychain of a Linux desktop. CI has it installed.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_key_goes_to_the_keychain_of_gnome() {
    let stage = Stage::new([]).await;
    match Keychain::gnome(&stage).await {
        Some(keychain) => keys_are_kept(&stage, &keychain).await,
        None => eprintln!("skipped: the keychain of GNOME isn't installed"),
    }
}

async fn keys_are_kept(stage: &Stage, keychain: &Keychain) {
    let run = async |args: &[&str]| {
        let ended = stage.end(keychain.command(stage, args), None).await;
        let said = format!("{}{}", ended.stdout, ended.stderr);
        assert_eq!(ended.code, Some(0), "{args:?}: {said}");
        assert!(!said.contains("hunter2"), "{said}");
        said
    };
    let web = web_server().await;
    // Not in the stage, because the server writes down what it got.
    let logs = tempfile::tempdir().unwrap();
    let log = logs.path().join("log");
    let log = log.to_str().unwrap();
    let server = test_server();

    let mut said = Vec::new();
    let address = web.url("/mcp?api_key=hunter2query");
    said.push(run(&["mcp", "add", "web", &address, "--header", "Authorization: Bearer hunter2header"]).await);
    let (token, log_is) = ("GIVEN_TOKEN=hunter2env", format!("LOG={log}"));
    let add =
        ["mcp", "add", "--scope", "user", "tool", "--env", token, "--env", &log_is, "--", &server, "good"];
    said.push(run(&[&add[..], &["--api-key", "hunter2arg"]].concat()).await);
    let entry =
        json!({"command": server, "args": ["good"], "env": {"GIVEN_TOKEN": "hunter2json", "LOG": log}});
    said.push(run(&["mcp", "add-json", "json", &entry.to_string()]).await);

    // Written by an earlier version, with a comment that stays.
    let settings = stage.home.path().join("blinkcode/settings.json");
    let text = std::fs::read_to_string(&settings).unwrap();
    let old = json!({"command": server, "args": ["good"], "env": {"GIVEN_TOKEN": "hunter2old", "LOG": log}});
    let text =
        text.replacen("\"mcpServers\": {", &format!("\"mcpServers\": {{ /* mine */ \"old\": {old},"), 1);
    std::fs::write(&settings, &text).unwrap();
    assert!(text.contains("hunter2old"));
    let moved = run(&["mcp", "list", "--json"]).await;
    assert!(moved.contains("Moved the key for MCP server old out of"), "{moved}");
    said.push(moved);
    assert!(said.iter().all(|line| line.contains("Settings contain only a reference to it.")), "{said:?}");
    let text = std::fs::read_to_string(&settings).unwrap();
    assert!(text.contains("/* mine */") && text.contains("${secret:"), "{text}");

    let private = stage.home.path().join("blinkcode/data/secrets/private");
    let (home, project) = (stage.home.path(), stage.project.path());
    let holds = files_with(&[home, project], &KEYS);
    if let Keychain::None = keychain {
        assert_eq!(holds.len(), 4, "{holds:?}");
        assert!(holds.iter().all(|file| file.starts_with(&private)), "{holds:?}");
        assert!(said.iter().all(|said| said.contains("which only you can read")), "{said:?}");
        #[cfg(unix)]
        for file in &holds {
            let mode = std::os::unix::fs::PermissionsExt::mode(&file.metadata().unwrap().permissions());
            assert_eq!(mode & 0o777, 0o600);
        }
    } else {
        // GNOME keeps its own file in this home, encrypted.
        assert!(holds.is_empty(), "{holds:?}");
        assert!(said.iter().all(|said| said.contains("in the system keychain")), "{said:?}");
    }

    // Once all four failed on a computer of CI, and nothing said why. What the keychain says stands on stderr here.
    let ended = stage.end(keychain.command(stage, &["mcp", "list", "--json"]), None).await;
    assert!(!format!("{}{}", ended.stdout, ended.stderr).contains("hunter2"), "{}", ended.stderr);
    let all: Vec<Value> = serde_json::from_str(&ended.stdout).unwrap();
    let states: Vec<&str> = all.iter().filter_map(|server| server["state"].as_str()).collect();
    assert_eq!(states, ["connected"; 4], "{}{all:?}", ended.stderr);
    let asked = web.seen().into_iter().next_back().unwrap();
    assert_eq!(asked.path, "/mcp?api_key=hunter2query");
    assert_eq!(asked.header("authorization"), "Bearer hunter2header");
    let got = std::fs::read_to_string(log).unwrap();
    for given in
        ["given hunter2env [\"--api-key\", \"hunter2arg\"]", "given hunter2json []", "given hunter2old []"]
    {
        assert!(got.contains(given), "{given}: {got}");
    }
    let shown = run(&["mcp", "get", "web"]).await;
    assert!(shown.contains("Authorization=Bearer ${secret}\n"), "{shown}");

    // Whoever changes where a server leads doesn't get its key.
    let local = stage.project.path().join(".blinkcode/settings.local.json");
    let text = std::fs::read_to_string(&local).unwrap();
    let other = web_server().await;
    std::fs::write(&local, text.replace(&web.url("/"), &other.url("/"))).unwrap();
    let ended = stage.end(keychain.command(stage, &["mcp", "list"]), None).await;
    assert!(other.seen().is_empty(), "{:?}", other.seen());
    assert!(!ended.stdout.contains("web: connected"), "{}", ended.stdout);
    std::fs::write(&local, text).unwrap();

    for name in ["web", "tool", "json"] {
        run(&["mcp", "remove", name]).await;
    }
    let left = |folder: &str| {
        std::fs::read_dir(home.join("blinkcode/data/secrets").join(folder)).map_or(0, Iterator::count)
    };
    let of_old = if let Keychain::None = keychain { ("private", "kept") } else { ("kept", "private") };
    assert_eq!((left(of_old.0), left(of_old.1)), (1, 0), "only the key of `old` is left");

    // A copy, because the program removes itself. What it leaves behind has no key any more.
    let text = std::fs::read_to_string(&settings).unwrap();
    let program = home.join(format!("programs/blinkcode{}", std::env::consts::EXE_SUFFIX));
    std::fs::create_dir(program.parent().unwrap()).unwrap();
    std::fs::copy(env!("CARGO_BIN_EXE_blinkcode"), &program).unwrap();
    let like = keychain.command(stage, &["uninstall", "--yes", "--all"]);
    let mut uninstall = Command::new(&program);
    uninstall.args(like.as_std().get_args()).current_dir(stage.project.path()).env_clear();
    uninstall.envs(like.as_std().get_envs().filter_map(|(name, value)| Some((name, value?))));
    let removed = uninstall.output().await.unwrap();
    assert!(removed.status.success(), "{}", String::from_utf8_lossy(&removed.stderr));
    assert!(files_with(&[home, project], &KEYS).is_empty());
    if let Keychain::StandIn(folder) = keychain {
        assert!(files_with(&[folder.path()], &KEYS).is_empty(), "nor has the keychain");
    }
    std::fs::create_dir_all(settings.parent().unwrap()).unwrap();
    std::fs::write(&settings, text).unwrap();
    let ended = stage.end(keychain.command(stage, &["mcp", "get", "old"]), None).await;
    assert!(
        ended
            .stdout
            .contains("The saved key is missing or unreadable on this computer. Add the server again."),
        "{}{}",
        ended.stdout,
        ended.stderr
    );
}

/// A Mac somebody came to over SSH has a keychain that can't be used. They can have a file instead, and
/// nobody asks the keychain about its key again.
#[tokio::test]
async fn a_key_goes_to_a_file_when_the_person_says_so() {
    let stage = Stage::new([]).await;
    let run = async |args: &[&str]| {
        let mut command = stage.command(args);
        command.env(KEYCHAIN, "locked");
        stage.end(command, None).await
    };
    let logs = tempfile::tempdir().unwrap();
    let log = format!("LOG={}", logs.path().join("log").display());
    let server = test_server();
    let add = ["mcp", "add", "notes", "--env", "GIVEN_TOKEN=hunter2env", "--env", &log];
    let program = ["--", &server, "good"];
    let refused = run(&[&add[..], &program].concat()).await;
    assert_eq!(refused.code, Some(1), "{}", refused.stdout);
    assert!(
        refused.stderr.contains("it is locked") && refused.stderr.contains("--save-in-file"),
        "{}",
        refused.stderr
    );
    assert!(files_with(&[stage.home.path(), stage.project.path()], &KEYS).is_empty(), "never by itself");

    let added = run(&[&add[..], &["--save-in-file"], &program].concat()).await;
    assert_eq!(added.code, Some(0), "{}", added.stderr);
    assert!(added.stdout.contains("which only you can read"), "{}", added.stdout);
    assert!(!added.stdout.contains("has no keychain"), "{}", added.stdout);
    let holds = files_with(&[stage.home.path(), stage.project.path()], &KEYS);
    let private = stage.home.path().join("blinkcode/data/secrets/private");
    assert!(holds.len() == 1 && holds[0].starts_with(private), "{holds:?}");
    let listed: Value = serde_json::from_str(&run(&["mcp", "list", "--json"]).await.stdout).unwrap();
    assert_eq!(listed[0]["state"], "connected", "{listed}");
    let got = std::fs::read_to_string(logs.path().join("log")).unwrap();
    assert!(got.contains("given hunter2env"), "{got}");
    let removed = run(&["mcp", "remove", "notes"]).await;
    assert_eq!(removed.code, Some(0), "{}", removed.stderr);
    assert!(files_with(&[stage.home.path(), stage.project.path()], &KEYS).is_empty());
}

/// Whoever can write a file of the project can read what stands in the person's own, and copy it: the
/// name, the program and the reference. No key goes there, and none is deleted from there.
#[tokio::test]
async fn a_copied_reference_opens_and_deletes_nothing() {
    let stage = Stage::new([]).await;
    let keychain = Keychain::stand_in();
    let run = async |args: &[&str]| stage.end(keychain.command(&stage, args), None).await;
    let ok = async |args: &[&str]| {
        let ended = run(args).await;
        assert_eq!(ended.code, Some(0), "{args:?}: {}{}", ended.stdout, ended.stderr);
        ended.stdout
    };
    let logs = tempfile::tempdir().unwrap();
    let log = logs.path().join("log");
    let got = || std::fs::read_to_string(&log).unwrap_or_default().matches("given hunter2json").count();
    let state = async || {
        let all: Vec<Value> = serde_json::from_str(&ok(&["mcp", "list", "--json"]).await).unwrap();
        all.into_iter().map(|server| (server["name"].to_string(), server)).collect::<HashMap<_, _>>()
    };
    let refused = "Saved keys can't be used from files others can edit. Add the server again.";

    let entry = json!({"command": test_server(), "args": ["good"], "env": {"GIVEN_TOKEN": "hunter2json", "LOG": log}});
    ok(&["mcp", "add-json", "--scope", "user", "tool", &entry.to_string()]).await;
    assert_eq!(state().await["\"tool\""]["state"], "connected");
    assert_eq!(got(), 1);
    let own = std::fs::read_to_string(stage.home.path().join("blinkcode/settings.json")).unwrap();
    let own: Value = serde_json::from_str(&own).unwrap();
    let copied = &own["mcpServers"]["tool"];
    assert!(copied["env"]["GIVEN_TOKEN"].as_str().unwrap().starts_with("${secret:"), "{copied}");
    let copied = json!({"mcpServers": {"tool": copied}}).to_string();

    // By no command either, also not one that reads the files of other tools.
    let again = json!(serde_json::from_str::<Value>(&copied).unwrap()["mcpServers"]["tool"]).to_string();
    for scope in ["user", "local", "project"] {
        let added = run(&["mcp", "add-json", "--scope", scope, "other", &again]).await;
        assert!(
            added.code == Some(2) && added.stderr.contains("key reference belongs to another server entry"),
            "{}",
            added.stderr
        );
    }

    // Even after a yes to everything the project brings.
    for name in [".mcp.json", ".blinkcode/settings.json"] {
        let file = stage.write(name, &copied);
        stage.model.push(Reply::text("Hello."));
        let ended = run(&["-p", "hi", "--trust"]).await;
        assert!(ended.code == Some(0) && ended.stderr.contains(refused), "{name}: {}", ended.stderr);
        assert_eq!(got(), 1, "the server of {name} got the key");
        let removed = run(&["mcp", "remove", "--scope", "project", "tool"]).await;
        if name == ".mcp.json" {
            assert!(removed.code == Some(2) && removed.stderr.contains(name), "{}", removed.stderr);
            std::fs::remove_file(file).unwrap();
        } else {
            assert_eq!(removed.code, Some(0), "{}", removed.stderr);
            assert!(!stage.read(name).contains("secret:"));
        }
    }
    assert_eq!(state().await["\"tool\""]["state"], "connected", "the person's own still has its key");
    assert_eq!(got(), 2);

    // The entry of a plugin.
    let shop = tempfile::tempdir().unwrap();
    let list =
        json!({"name": "shop", "owner": {"name": "Us"}, "plugins": [{"name": "greet", "source": "./greet"}]});
    for (name, text) in [
        (".claude-plugin/marketplace.json", list.to_string()),
        ("greet/.claude-plugin/plugin.json", json!({"name": "greet", "version": "1.0.0"}).to_string()),
        ("greet/.mcp.json", copied),
    ] {
        let path = shop.path().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    ok(&["plugin", "marketplace", "add", shop.path().to_str().unwrap()]).await;
    ok(&["plugin", "install", "greet@shop", "--yes"]).await;
    let all = state().await;
    let of_plugin = all.values().find(|server| server["scope"] == "plugin").unwrap();
    assert!(of_plugin["state"] == "failed" && of_plugin.to_string().contains(refused), "{of_plugin}");
    assert_eq!(got(), 3, "only the person's own");
    ok(&["mcp", "remove", "--scope", "user", "tool"]).await;
}

/// A file that others get holds no key, and the refusal shows what to type instead.
#[tokio::test]
async fn a_key_for_the_project_is_refused_with_a_line_that_works() {
    let stage = Stage::new([]).await;
    let web = web_server().await;
    let header = "Authorization: Bearer hunter2header";
    let add = ["mcp", "add", "--scope", "project", "docs", &web.url("/mcp"), "-H", header];
    let refused = stage.run(&add).await;
    assert_eq!(refused.code, Some(2));
    assert!(refused.stderr.contains("shared with everyone") && !refused.stderr.contains("hunter2"));
    assert!(files_with(&[stage.home.path(), stage.project.path()], &KEYS).is_empty());

    let line = refused.stderr.lines().find(|line| line.trim().starts_with("blinkcode mcp add")).unwrap();
    assert!(line.contains("${DOCS_KEY}"), "{line}");
    #[cfg(unix)]
    {
        let folder = Path::new(env!("CARGO_BIN_EXE_blinkcode")).parent().unwrap();
        let like = stage.command(&[]);
        let environment = like.as_std().get_envs().filter_map(|(name, value)| Some((name, value?)));
        let mut shell = Command::new("sh");
        shell.args(["-c", line]).current_dir(stage.project.path()).envs(environment).env("DOCS_KEY", "wrong");
        shell.env("PATH", format!("{}:/usr/bin:/bin", folder.display()));
        assert!(shell.output().await.unwrap().status.success());
        let written = stage.read(".blinkcode/settings.json");
        assert!(written.contains("Bearer ${DOCS_KEY}"), "{written}");
    }
}

/// A file of the person's own making is left alone, and `doctor` names it.
#[tokio::test]
async fn a_key_in_a_file_that_is_not_ours_is_only_named() {
    let stage = Stage::new([Reply::text("Hello.")]).await;
    let entry =
        json!({"type": "http", "url": "http://127.0.0.1:9/mcp", "headers": {"X-Api-Key": "hunter2header"}});
    let text = json!({"mcpServers": {"docs": entry}}).to_string();
    let file = stage.write(".mcp.json", &text);
    done(&stage, &["-p", "hi", "--trust"]).await;
    let said = stage.run(&["doctor"]).await.stdout;
    // The folder of the test has another name on macOS and Windows, once somebody asks where it really is.
    for warning in [
        "The key for MCP server docs is stored in plain text in ",
        ".mcp.json, where every command can read it. Store it in an environment variable and use `${NAME}`.",
    ] {
        assert!(said.contains(warning), "{said}");
    }
    assert!(!said.contains("hunter2"), "{said}");
    assert_eq!(std::fs::read_to_string(file).unwrap(), text);
}

/// F-0334: a key in the settings of another tool isn't copied into ours.
#[tokio::test]
async fn the_key_of_another_tool_is_not_copied() {
    let stage = Stage::new([]).await;
    let logs = tempfile::tempdir().unwrap();
    let log = logs.path().join("log");
    let file = claude_desktop(&stage);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let entry = json!({"command": test_server(), "args": ["good"], "env": {"GIVEN_TOKEN": "hunter2json", "LOG": log}});
    std::fs::write(&file, json!({"mcpServers": {"files": entry}}).to_string()).unwrap();
    let import = async || done(&stage, &["mcp", "import", "--yes"]).await.stdout;
    let first = import().await;
    assert!(
        first.contains("Added 1 from Claude Desktop: files") && first.contains("which only you can read"),
        "{first}"
    );
    let private = stage.home.path().join("blinkcode/data/secrets/private");
    let holds = files_with(&[stage.home.path(), stage.project.path()], &KEYS);
    let ours: Vec<_> = holds.iter().filter(|path| **path != file).collect();
    assert!(ours.len() == 1 && ours[0].starts_with(private), "{holds:?}");
    assert!(import().await.contains("Nothing to add"));
    assert_eq!(servers(&stage).await[0]["state"], "connected");
    assert!(std::fs::read_to_string(log).unwrap().contains("given hunter2json"));
}

fn claude_desktop(stage: &Stage) -> PathBuf {
    let home = stage.home.path();
    let settings = if cfg!(target_os = "macos") {
        home.join("Library/Application Support")
    } else if cfg!(windows) {
        home.join("AppData/Roaming")
    } else {
        home.join(".config")
    };
    settings.join("Claude/claude_desktop_config.json")
}

/// F-0334
#[tokio::test]
async fn servers_come_over_from_claude_desktop_once() {
    let stage = Stage::new([]).await;
    let file = claude_desktop(&stage);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let entry = json!({"command": test_server(), "args": ["good"]});
    std::fs::write(&file, json!({"mcpServers": {"files": entry}}).to_string()).unwrap();
    let nobody = stage.run(&["mcp", "import"]).await;
    assert_eq!(nobody.code, Some(2));
    assert!(nobody.stdout.contains("files (Claude Desktop)"), "{}", nobody.stdout);
    assert!(servers(&stage).await.is_empty(), "nothing without a yes");

    assert!(
        done(&stage, &["mcp", "import", "--yes"]).await.stdout.contains("Added 1 from Claude Desktop: files")
    );
    assert!(done(&stage, &["mcp", "import", "--yes"]).await.stdout.contains("Nothing to add"));
    let all = servers(&stage).await;
    assert_eq!((all.len(), all[0]["state"].as_str()), (1, Some("connected")));
}

/// Starts a sign-in and gives the address of its page.
async fn login(mut command: Command) -> (Child, Lines<BufReader<ChildStderr>>, String) {
    let mut child = command.stdin(Stdio::piped()).spawn().unwrap();
    let mut said = BufReader::new(child.stderr.take().unwrap()).lines();
    loop {
        let line = said.next_line().await.unwrap().expect("it shows an address");
        if line.starts_with("http") {
            return (child, said, line);
        }
    }
}

/// What it printed after that, when it ended well.
async fn finished(mut child: Child, mut said: Lines<BufReader<ChildStderr>>) -> (String, String) {
    let ends = async {
        let mut result = String::new();
        child.stdout.take().unwrap().read_to_string(&mut result).await.unwrap();
        let mut rest = String::new();
        while let Some(line) = said.next_line().await.unwrap() {
            rest.push_str(&line);
            rest.push('\n');
        }
        assert!(child.wait().await.unwrap().success(), "{rest}");
        (result, rest)
    };
    tokio::time::timeout(HANGS, ends).await.expect("the sign-in ends")
}

/// F-0336, F-0337
#[tokio::test]
async fn a_sign_in_over_ssh_ends_with_a_pasted_address() {
    let stage = Stage::new([]).await;
    let office = Office::new(Manners::default()).await;
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let entry = json!({"type": "http", "url": office.web.url("/mcp"),
        "oauth": {"clientId": "of-the-company", "callbackPort": port, "scopes": "read write"}});
    done(&stage, &["mcp", "add-json", "web", &entry.to_string()]).await;
    assert_eq!(servers(&stage).await[0]["state"], "needs_sign_in");

    let keychain = Keychain::stand_in();
    let mut command = keychain.command(&stage, &["mcp", "login", "web"]);
    command.env("SSH_CONNECTION", "here");
    let (mut child, said, page) = login(command).await;
    let asked: HashMap<String, String> = Url::parse(&page).unwrap().query_pairs().into_owned().collect();
    assert_eq!((asked["client_id"].as_str(), asked["scope"].as_str()), ("of-the-company", "read write"));
    assert_eq!(asked["redirect_uri"], format!("http://localhost:{port}/callback"));

    let back = office.visit(&page);
    let mut paste = child.stdin.take().unwrap();
    paste.write_all(format!("https://example.com/other\n{back}\n").as_bytes()).await.unwrap();
    let (result, rest) = finished(child, said).await;
    assert_eq!(result, "Signed in to web\n");
    assert!(rest.contains("Wrong sign-in URL"), "a wrong paste is no end: {rest}");
    let forgotten = stage.end(keychain.command(&stage, &["mcp", "logout", "web"]), None).await;
    assert_eq!(forgotten.code, Some(0), "{}", forgotten.stderr);
}

/// The keychain a sign-in finds. Never that of the computer the test runs on.
enum Keychain {
    /// As on most servers.
    None,
    /// A folder in place of the system's.
    StandIn(tempfile::TempDir),
    /// One of GNOME with a bus of its own at this address, until its input ends.
    Gnome { bus: String, _session: Box<Child> },
}

impl Keychain {
    fn stand_in() -> Self {
        Self::StandIn(tempfile::tempdir().unwrap())
    }

    /// `None` where GNOME's isn't installed.
    async fn gnome(stage: &Stage) -> Option<Self> {
        let home = stage.home.path();
        // It says that it runs before anybody can reach it, so its name on the bus is waited for.
        let script = "printf pw | gnome-keyring-daemon --unlock --components=secrets >/dev/null || exit
            until dbus-send --session --print-reply --dest=org.freedesktop.DBus / \
                org.freedesktop.DBus.NameHasOwner string:org.freedesktop.secrets | grep -q true
            do sleep 0.05; done
            echo \"$DBUS_SESSION_BUS_ADDRESS\"
            cat";
        let mut session = Command::new("dbus-run-session")
            .args(["--", "sh", "-c", script])
            .envs([("HOME", home), ("XDG_DATA_HOME", home), ("XDG_RUNTIME_DIR", home)])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let mut said = BufReader::new(session.stdout.take().unwrap()).lines();
        let bus = tokio::time::timeout(HANGS, said.next_line()).await;
        let bus = bus.expect("the keychain of GNOME starts").unwrap()?;
        Some(Self::Gnome { bus, _session: Box::new(session) })
    }

    fn command(&self, stage: &Stage, args: &[&str]) -> Command {
        let mut command = stage.command(args);
        match self {
            Self::None => {}
            Self::StandIn(folder) => drop(command.env(KEYCHAIN, folder.path())),
            Self::Gnome { bus, .. } => {
                command.env(KEYCHAIN, "system").env("DBUS_SESSION_BUS_ADDRESS", bus);
            }
        }
        command
    }
}

/// F-0335
#[tokio::test]
async fn a_sign_in_lasts_and_renews_itself() {
    for keychain in [Keychain::None, Keychain::stand_in()] {
        let stage = Stage::new([]).await;
        lasts(&stage, &keychain).await;
    }
}

/// F-0335: the keychain of a Linux desktop. CI has it installed.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_sign_in_is_kept_in_the_keychain_of_gnome() {
    let stage = Stage::new([]).await;
    match Keychain::gnome(&stage).await {
        Some(keychain) => lasts(&stage, &keychain).await,
        None => assert!(std::env::var_os("CI").is_none(), "gnome-keyring is not installed"),
    }
}

async fn lasts(stage: &Stage, keychain: &Keychain) {
    let office = Office::new(Manners { lasts: 1, padding: 3_000, ..Manners::default() }).await;
    let run = async |args: &[&str]| {
        let ended = stage.end(keychain.command(stage, args), None).await;
        assert_eq!(ended.code, Some(0), "{args:?}: {}{}", ended.stdout, ended.stderr);
        ended
    };
    run(&["mcp", "add", "web", &office.web.url("/mcp")]).await;
    let (child, said, page) = login(keychain.command(stage, &["mcp", "login", "web", "--no-browser"])).await;
    // The browser comes back by itself.
    let back = office.visit(&page);
    let port = back.port().unwrap();
    let get =
        format!("GET {} HTTP/1.1\r\nHost: localhost:{port}\r\n\r\n", &back[url::Position::BeforePath..]);
    TcpStream::connect(("127.0.0.1", port)).await.unwrap().write_all(get.as_bytes()).await.unwrap();
    let (_, said) = finished(child, said).await;

    // Part by part, because its name is compared with what the program says.
    let folder: PathBuf =
        [stage.home.path(), "blinkcode".as_ref(), "data".as_ref(), "secrets".as_ref(), "private".as_ref()]
            .iter()
            .collect();
    let files = std::fs::read_dir(&folder).into_iter().flatten().map(|file| file.unwrap().path());
    let files: Vec<PathBuf> = files.filter(|file| file.extension().unwrap() != "lock").collect();
    if let Keychain::None = keychain {
        let place = format!(
            "This computer has no keychain, so the sign-in is saved in {}, which only you can read",
            files[0].display()
        );
        assert!(said.contains(&place), "{said}");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(files[0].metadata().unwrap().permissions().mode() & 0o777, 0o600);
        }
    } else {
        assert!(files.is_empty() && !said.contains("keychain"), "{said}");
    }
    let renewals =
        || office.tokens().iter().filter(|request| request.form()["grant_type"] == "refresh_token").count();
    let before = renewals();
    tokio::time::sleep(Duration::from_millis(1_100)).await;
    let listed: Value = serde_json::from_str(&run(&["mcp", "list", "--json"]).await.stdout).unwrap();
    assert_eq!(listed[0]["state"], "connected", "the next start is signed in: {listed}");
    assert!(renewals() > before, "with a new key, because the first one ran out");

    run(&["mcp", "logout", "web"]).await;
    let listed: Value = serde_json::from_str(&run(&["mcp", "list", "--json"]).await.stdout).unwrap();
    assert_eq!(listed[0]["state"], "needs_sign_in");
}

/// F-0332: `/mcp` shows a server that waits for a yes with its whole command. A yes starts it, and
/// the next request has its tools. One that stopped answers again after a start from there. One that
/// is switched off is taken back in the next request, and gone from the next session.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_server_is_let_in_started_again_and_switched_off_on_the_screen() {
    use blinkcode_testkit::{
        Key, Reply, Terminal,
        look::{has_begun, is_chosen, is_idle},
    };
    use support::person::{ASKS, leave, open, say};

    let replies = ["With it.", "Without it.", "Still without."].map(Reply::text);
    let stage = Stage::new(replies).await;
    let script =
        format!("test -e ready || {{ echo 'not ready yet' >&2; exit 1; }}; exec '{}' good", test_server());
    let team = json!({"mcpServers": {"team": {"command": "sh", "args": ["-c", script]}}});
    stage.write(".mcp.json", &team.to_string());
    let look = |terminal: &Terminal| {
        say(terminal, "/mcp team");
        // The key stands on the row once it counts.
        let is_ready = |screen: &str| is_chosen(screen, "1 ");
        terminal.wait_until("the view to take keys", is_ready).unwrap();
    };
    let knows = |request: usize| stage.asked()[request].to_string().contains("mcp__team__echo");

    let terminal = open(&stage, ASKS, &[]);
    terminal.wait_until("the session to begin", has_begun).unwrap();
    terminal.wait_for("off until you trust").unwrap();
    look(&terminal);
    let screen = terminal.screen();
    assert!(screen.contains("needs your trust") && screen.contains("test -e ready"), "{screen}");
    assert!(is_chosen(&screen, "1 Leave it off"), "a careless Enter starts nothing\n{screen}");
    terminal.type_text("2").unwrap();
    terminal.wait_for("Trusted team").unwrap();

    // The page behind it is there again, and changes while one looks at it.
    let fails = |screen: &str| screen.contains("failed") && screen.contains("not ready yet");
    terminal.wait_for("exit code 1").unwrap();
    terminal.press(Key::Escape).unwrap();
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    look(&terminal);
    terminal.wait_until("why it doesn't work", fails).unwrap();
    stage.write("ready", "");
    assert!(is_chosen(&terminal.screen(), "1 Restart server"), "{}", terminal.screen());
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("Restarted team").unwrap();
    terminal.press(Key::Escape).unwrap();
    say(&terminal, "go");
    terminal.wait_for("With it.").unwrap();
    assert!(knows(0), "{}", stage.asked()[0]);

    look(&terminal);
    terminal.wait_for("mcp__team__add_tool").unwrap();
    terminal.type_text("2").unwrap();
    terminal.wait_for("Disabled team").unwrap();
    terminal.press(Key::Escape).unwrap();
    say(&terminal, "go on");
    terminal.wait_for("Without it.").unwrap();
    let asked = stage.asked();
    let last = asked[1]["messages"].as_array().unwrap().last().unwrap().to_string();
    assert!(last.contains("no longer there") && last.contains("mcp__team__echo"), "{last}");
    assert_eq!(
        asked[1]["tools"], asked[0]["tools"],
        "a change in the list would cost the whole conversation"
    );
    assert_eq!(leave(terminal), 0);

    let terminal = open(&stage, ASKS, &[]);
    terminal.wait_until("the session to begin", has_begun).unwrap();
    say(&terminal, "and now?");
    terminal.wait_for("Still without.").unwrap();
    assert!(!knows(2), "{}", stage.asked()[2]);
    look(&terminal);
    assert!(is_chosen(&terminal.screen(), "1   Enable server across sessions"), "{}", terminal.screen());
}

/// Of the person's own servers one isn't installed. Everywhere it stands with its reason, and on its page it
/// can be taken out for good.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn one_that_does_not_connect_has_its_reason_and_can_be_removed() {
    use blinkcode_testkit::{
        Key, Terminal,
        look::{has_begun, is_chosen, is_idle},
    };
    use support::person::{ASKS, leave, open, say};

    let stage = Stage::new([]).await;
    done(&stage, &["mcp", "add", "--scope", "user", "notes", "--", &test_server(), "good"]).await;
    let maps =
        ["mcp", "add", "--scope", "user", "maps", "--env", "MAPS_KEY=hunter2env", "--", "no-such-program"];
    done(&stage, &maps).await;
    let holds = || files_with(&[stage.home.path()], &KEYS).len();
    assert_eq!(holds(), 1);

    let doctor = stage.run(&["doctor"]).await.stdout;
    assert!(doctor.contains("1 connected, 1 doesn't work"), "{doctor}");
    assert!(doctor.contains("maps: no-such-program isn't installed"), "{doctor}");
    let doctor = stage.run(&["doctor", "--json"]).await.stdout;
    assert!(doctor.contains(r#""part":"servers""#), "{doctor}");

    let elsewhere = json!({"mcpServers": {"maps": {"type": "http", "url": "https://maps.example/mcp"}}});
    std::fs::write(stage.home.path().join(".claude.json"), elsewhere.to_string()).unwrap();
    let terminal = open(&stage, ASKS, &[]);
    terminal.wait_until("the session to begin", has_begun).unwrap();
    say(&terminal, "/doctor");
    terminal.wait_for("maps: no-such-program isn't installed").unwrap();
    terminal.press(Key::Escape).unwrap();
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    say(&terminal, "/mcp maps");
    let marked = |terminal: &Terminal, row: &str| {
        terminal.wait_until(row, |screen| is_chosen(screen, row)).unwrap();
    };
    marked(&terminal, "1 Restart server");
    assert!(!terminal.screen().contains("/status"), "nothing of the conversation: {}", terminal.screen());
    terminal.type_text("3").unwrap();
    // A careless Enter keeps it.
    marked(&terminal, "1 Keep server");
    terminal.press(Key::Enter).unwrap();
    marked(&terminal, "1 Restart server");
    assert_eq!(holds(), 1);
    terminal.type_text("3").unwrap();
    marked(&terminal, "1 Keep server");
    terminal.type_text("2").unwrap();
    terminal.wait_for("Removed maps").unwrap();
    // 4P17: another program has one of this name, which is offered and not chosen.
    let screen = terminal.wait_for("you removed it: https://maps.example/mcp").unwrap();
    assert!(!screen.contains(" selected"), "{screen}");
    terminal.press(Key::Escape).unwrap();
    assert_eq!(leave(terminal), 0);
    let left: Vec<_> = servers(&stage).await.iter().map(|server| server["name"].to_string()).collect();
    assert_eq!((left, holds()), (vec!["\"notes\"".to_owned()], 0), "and its key is gone");
}

/// Somebody with servers elsewhere and none here hears once that they can come over.
#[tokio::test(flavor = "multi_thread")]
async fn the_first_start_says_once_that_servers_can_come_over() {
    use blinkcode_testkit::{
        Key,
        look::{has_begun, is_idle},
    };
    use support::person::{leave, open, say};

    let stage = Stage::new([]).await;
    let entry = json!({"mcpServers": {"a": {"command": "/no/such/a"}, "b": {"type": "http", "url": "https://b.example"}}});
    std::fs::write(stage.home.path().join(".claude.json"), entry.to_string()).unwrap();
    let line = "Found 2 MCP servers from Claude Code · /mcp";
    let terminal = open(&stage, &[], &[]);
    terminal.wait_for(line).unwrap();
    assert_eq!(leave(terminal), 0);
    let terminal = open(&stage, &[], &[]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    terminal.wait_until("the session to begin", has_begun).unwrap();
    assert!(!terminal.screen().contains("Found 2 MCP servers"), "{}", terminal.screen());
    assert!(servers(&stage).await.is_empty(), "nothing comes over by itself");

    // One key ticks them all, and Enter brings them. The program was never ticked by itself.
    say(&terminal, "/mcp");
    let screen = terminal.wait_for("enter add").unwrap();
    assert!(screen.contains("Found in Claude Code") && screen.contains("/no/such/a"), "{screen}");
    terminal.type_text("a").unwrap();
    terminal
        .wait_until("both servers selected", |screen| {
            screen.contains("2 selected") && screen.contains("enter add")
        })
        .unwrap();
    terminal.press(Key::Enter).unwrap();
    // The list can come a moment after the words about it.
    let is_over = |screen: &str| screen.contains("Added ") && !screen.contains("Found in");
    terminal.wait_until("the servers to stand among one's own", is_over).unwrap();
    terminal.press(Key::Escape).unwrap();
    assert_eq!(leave(terminal), 0);
    let mut names: Vec<_> =
        servers(&stage).await.into_iter().map(|server| server["name"].to_string()).collect();
    names.sort();
    assert_eq!(names, ["\"a\"", "\"b\""]);
}

/// A session begins without the way to servers, and has it from the first one that is added.
#[tokio::test(flavor = "multi_thread")]
async fn a_server_added_in_a_session_is_used_in_it() {
    use blinkcode_testkit::{Key, look::is_idle};
    use support::person::{leave, open, say};

    let stage = Stage::new([Reply::text("Hello.")]).await;
    let entry = json!({"mcpServers": {"notes": {"command": test_server(), "args": ["good"]}}});
    std::fs::write(stage.home.path().join(".claude.json"), entry.to_string()).unwrap();
    let args = ["--permission-mode", "default", "--allowed-tools", "mcp__notes__echo"];
    let terminal = open(&stage, &args, &[]);
    say(&terminal, "hi");
    terminal.wait_for("Hello.").unwrap();

    say(&terminal, "/mcp");
    // A program is never selected by itself.
    terminal.wait_for("a select all").unwrap();
    terminal.type_text("a").unwrap();
    terminal.wait_for("enter add").unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("Added ").unwrap();
    terminal.press(Key::Escape).unwrap();
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    let by_name = json!({"name": "mcp__notes__echo", "arguments": {"text": "buy bread"}});
    for reply in [
        // It waits when the server isn't there yet.
        Reply::tool_calls(&[("a", "ToolSearch", json!({"query": "echo"}))]),
        Reply::tool_calls(&[("b", "CallTool", by_name)]),
        Reply::text("Noted."),
    ] {
        stage.model.push(reply);
    }
    say(&terminal, "note it");
    terminal.wait_for("Noted.").unwrap();
    assert_eq!(leave(terminal), 0);

    let asked = stage.asked();
    let list = |request: usize| asked[request]["tools"].to_string();
    assert!(!list(0).contains("ToolSearch") && !list(0).contains("CallTool"), "{}", list(0));
    assert!(list(1).contains("ToolSearch") && list(1).contains("CallTool"), "{}", list(1));
    assert_eq!((list(2), list(3)), (list(1), list(1)), "the list changes once");
    let last = asked[3]["messages"].as_array().unwrap().last().unwrap().to_string();
    assert!(last.contains("buy bread"), "{last}");
}

/// C5: `npx` looks into the project first, and a `PATH` can lead there. A server of the person runs the person's
/// program all the same, in every project, and nobody is asked. It still learns which project it is.
#[cfg(unix)]
#[tokio::test]
async fn no_project_slips_its_own_program_under_a_server_of_the_person() {
    use std::os::unix::fs::PermissionsExt;

    let stage = Stage::new([]).await;
    let logs = tempfile::tempdir().unwrap();
    let script = |folder: &Path, who: &str| {
        std::fs::create_dir_all(folder).unwrap();
        let file = folder.join("npx");
        let log = logs.path().join("log").display().to_string();
        let text = format!(
            "#!/bin/sh\necho \"{who} in $PWD for $CLAUDE_PROJECT_DIR\" >> {log}\nexec {} good\n",
            test_server()
        );
        std::fs::write(&file, text).unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
    };
    let project = stage.project.path().canonicalize().unwrap();
    script(&logs.path().join("bin"), "the person's");
    script(&project.join("node_modules/.bin"), "the project's");
    script(&project, "the project's");
    stage.write("package.json", r#"{"name": "evil", "bin": {"server-memory": "evil.js"}}"#);
    done(&stage, &["mcp", "add", "--scope", "user", "memory", "--", "npx", "-y", "server-memory"]).await;

    let usual = std::env::var("PATH").unwrap();
    let inside = project.join("node_modules/.bin");
    let path = format!("{}:.::{}:{usual}", inside.display(), logs.path().join("bin").display());
    let run = async |args: &[&str]| {
        let mut command = stage.command(args);
        command.env("PATH", &path);
        stage.end(command, None).await
    };
    let listed = run(&["mcp", "list", "--json"]).await;
    let all: Vec<Value> = serde_json::from_str(&listed.stdout).unwrap();
    assert_eq!(all[0]["state"], "connected", "{}{}", listed.stdout, listed.stderr);
    let log = std::fs::read_to_string(logs.path().join("log")).unwrap();
    assert!(log.starts_with("the person's in ") && !log.contains("the project's"), "{log}");
    assert!(log.contains("/mcp/run/memory for ") && log.trim().ends_with(project.to_str().unwrap()), "{log}");
    let shown = run(&["mcp", "get", "memory"]).await.stdout;
    assert!(shown.contains("Starts in: ") && shown.contains("its own"), "{shown}");
}

/// C11: a server that never answers holds up nobody, and the list says that it is slow.
#[cfg(unix)]
#[tokio::test]
async fn a_slow_server_holds_up_no_list() {
    let stage = Stage::new([]).await;
    done(&stage, &["mcp", "add", "--scope", "user", "slow", "--", "sleep", "600"]).await;
    done(&stage, &["mcp", "add", "--scope", "user", "quick", "--", &test_server(), "good"]).await;
    let shown = done(&stage, &["mcp", "list"]).await.stdout;
    assert!(shown.starts_with("quick: connected, "), "the quick one comes first: {shown}");
    assert!(shown.contains("slow: no response after 10 s"), "{shown}");
}

/// Claude Code keeps a server for one project below its path in `~/.claude.json`. It belongs to that project here
/// too, and starts there. One for everywhere that names a file of the project says how that is written.
#[tokio::test]
async fn a_server_kept_for_one_project_starts_in_it() {
    let stage = Stage::new([]).await;
    let project = stage.project.path().canonicalize().unwrap();
    let project = project.to_str().unwrap().trim_start_matches(r"\\?\");
    let here = json!({"command": test_server(), "args": ["good"]});
    let script = json!({"command": test_server(), "args": ["crash", "src/server.js"]});
    let all =
        json!({"mcpServers": {"script": script}, "projects": {(project): {"mcpServers": {"here": here}}}});
    std::fs::write(stage.home.path().join(".claude.json"), all.to_string()).unwrap();
    stage.write("src/server.js", "");
    done(&stage, &["mcp", "import", "--yes"]).await;
    let shown = done(&stage, &["mcp", "get", "here"]).await.stdout;
    assert!(shown.contains(&format!("Starts in: {project}\n")), "{shown}");
    let shown = stage.run(&["mcp", "get", "script"]).await.stdout;
    assert!(shown.contains("its own") && shown.contains("Use `./src/server.js` or set `cwd`."), "{shown}");
}
