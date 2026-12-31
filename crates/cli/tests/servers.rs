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

/// A program that is an MCP server. The word after it says how it behaves.
fn test_server() -> String {
    let test = std::env::current_exe().unwrap();
    let name = format!("examples/mcp_test_server{}", std::env::consts::EXE_SUFFIX);
    let found = test.ancestors().map(|folder| folder.join(&name)).find(|path| path.is_file());
    let found = found.expect("build it with `cargo build -p blinkcode-mcp --example mcp_test_server`");
    found.to_str().unwrap().to_owned()
}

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
        assert_eq!(list.matches("Not used, because this one is closer").count(), others, "{list}");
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
    assert!(done(&stage, &["mcp", "get", "team"]).await.stdout.contains("waits for your yes"));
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
    assert!(bad.stdout.contains("no config file"), "its last words: {}", bad.stdout);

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
    let stage = Stage::new([]).await;
    keys_are_kept(&stage, &Keychain::here()).await;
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
    assert!(moved.contains("The key of the MCP server old was moved out of"), "{moved}");
    said.push(moved);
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

    let all: Vec<Value> = serde_json::from_str(&run(&["mcp", "list", "--json"]).await).unwrap();
    let states: Vec<&str> = all.iter().filter_map(|server| server["state"].as_str()).collect();
    assert_eq!(states, ["connected"; 4], "{all:?}");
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
    assert!(!ended.stdout.contains("web: works"), "{}", ended.stdout);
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
    std::fs::create_dir_all(settings.parent().unwrap()).unwrap();
    std::fs::write(&settings, text).unwrap();
    let ended = stage.end(keychain.command(stage, &["mcp", "get", "old"]), None).await;
    assert!(ended.stdout.contains("its key is not on this computer"), "{}{}", ended.stdout, ended.stderr);
}

/// Whoever can write a file of the project can read what stands in the person's own, and copy it: the
/// name, the program and the reference. No key goes there, and none is deleted from there.
#[tokio::test]
async fn a_copied_reference_opens_and_deletes_nothing() {
    let stage = Stage::new([]).await;
    let keychain = Keychain::here();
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
    let refused = "can't be used from a file others can change";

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
        assert!(added.code == Some(2) && added.stderr.contains("kept for another entry"), "{}", added.stderr);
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
    assert!(said.contains("A key of the MCP server docs is written out in"), "{said}");
    assert!(said.contains(".mcp.json") && !said.contains("hunter2"), "{said}");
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
    let keychain = Keychain::here();
    let import = async || {
        let ended = stage.end(keychain.command(&stage, &["mcp", "import", "--yes"]), None).await;
        assert_eq!(ended.code, Some(0), "{}", ended.stderr);
        ended.stdout
    };
    // A real home has tools of its own.
    if let Keychain::System = keychain {
        return;
    }
    let first = import().await;
    assert!(first.contains("Added files") && first.contains("which only you can read"), "{first}");
    let private = stage.home.path().join("blinkcode/data/secrets/private");
    let holds = files_with(&[stage.home.path(), stage.project.path()], &KEYS);
    let ours: Vec<_> = holds.iter().filter(|path| **path != file).collect();
    assert!(ours.len() == 1 && ours[0].starts_with(private), "{holds:?}");
    assert!(import().await.contains("files is there already"));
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

    assert!(done(&stage, &["mcp", "import", "--yes"]).await.stdout.contains("Added files"));
    assert!(done(&stage, &["mcp", "import", "--yes"]).await.stdout.contains("files is there already"));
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
    tokio::time::timeout(Duration::from_secs(20), ends).await.expect("the sign-in ends within 20 s")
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

    let keychain = Keychain::here();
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
    assert_eq!(result, "Signed in to web.\n");
    assert!(rest.contains("not the page the sign-in ends on"), "a wrong paste is no end: {rest}");
    let forgotten = stage.end(keychain.command(&stage, &["mcp", "logout", "web"]), None).await;
    assert_eq!(forgotten.code, Some(0), "{}", forgotten.stderr);
}

/// The keychain a sign-in finds on this computer.
enum Keychain {
    /// As on most servers.
    None,
    /// A keychain belongs to the real home. Everything else stays in the stage.
    System,
    /// One of GNOME with a bus of its own at this address, until its input ends.
    Gnome { bus: String, _session: Box<Child> },
}

impl Keychain {
    fn here() -> Self {
        if cfg!(target_os = "linux") { Self::None } else { Self::System }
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
        let bus = tokio::time::timeout(Duration::from_secs(20), said.next_line()).await;
        let bus = bus.expect("the keychain of GNOME starts").unwrap()?;
        Some(Self::Gnome { bus, _session: Box::new(session) })
    }

    fn command(&self, stage: &Stage, args: &[&str]) -> Command {
        let mut command = stage.command(args);
        match self {
            Self::None => drop(command.env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nowhere")),
            Self::Gnome { bus, .. } => drop(command.env("DBUS_SESSION_BUS_ADDRESS", bus)),
            Self::System => {
                for name in ["HOME", "USERPROFILE", "LOCALAPPDATA", "APPDATA"] {
                    if let Some(value) = std::env::var_os(name) {
                        command.env(name, value);
                    }
                }
            }
        }
        command
    }
}

/// F-0335
#[tokio::test]
async fn a_sign_in_lasts_and_renews_itself() {
    let stage = Stage::new([]).await;
    lasts(&stage, &Keychain::here()).await;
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

    let folder = stage.home.path().join("blinkcode/data/secrets/private");
    let files = std::fs::read_dir(&folder).into_iter().flatten().map(|file| file.unwrap().path());
    let files: Vec<PathBuf> = files.filter(|file| file.extension().unwrap() != "lock").collect();
    if let Keychain::None = keychain {
        let place =
            format!("This computer has no keychain, so the sign-in is kept in {}", files[0].display());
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

/// Another program: it starts `blinkcode mcp serve`, lists the tools, makes these calls and hangs up.
async fn client(stage: &Stage, options: &[&str], calls: &[(&str, Value)]) -> (Vec<String>, Vec<Value>) {
    let mut child =
        stage.command(&[&["mcp", "serve"], options].concat()).stdin(Stdio::piped()).spawn().unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut output = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut ask = async |id: usize, method: &str, params: Value| {
        let message = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        input.write_all(format!("{message}\n").as_bytes()).await.unwrap();
        let line = tokio::time::timeout(Duration::from_secs(20), output.next_line()).await.unwrap();
        let answer: Value = serde_json::from_str(&line.unwrap().unwrap()).unwrap();
        assert_eq!(answer["id"], id, "{answer}");
        answer["result"].clone()
    };
    let hello = json!({"protocolVersion": "2025-06-18", "capabilities": {},
        "clientInfo": {"name": "another program", "version": "1"}});
    assert_eq!(ask(0, "initialize", hello).await["serverInfo"]["name"], "blinkcode");
    let listed = ask(1, "tools/list", json!({})).await;
    let names = listed["tools"].as_array().unwrap().iter();
    let names = names.map(|tool| tool["name"].as_str().unwrap().to_owned()).collect();
    let mut results = Vec::new();
    for (at, (name, input)) in calls.iter().enumerate() {
        results.push(ask(at + 2, "tools/call", json!({"name": name, "arguments": input})).await);
    }
    drop(input);
    let ended = ended(child).await;
    assert_eq!(ended.code, Some(0), "it ends with its client: {}", ended.stderr);
    (names, results)
}

fn said(result: &Value) -> &str {
    result["content"][0]["text"].as_str().unwrap()
}

/// The person's own settings.
fn settings(stage: &Stage, settings: &Value) {
    let folder = stage.home.path().join("blinkcode");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("settings.json"), settings.to_string()).unwrap();
}

/// F-0357
#[tokio::test]
async fn another_program_uses_our_tools_inside_our_rules() {
    // Anybody may read what lies in the folder for temporary files.
    let stage = Stage::apart().await;
    // For sessions the person watches. It doesn't count here.
    settings(&stage, &json!({"permissions": {"defaultMode": "acceptEdits", "deny": ["Read(kept/**)"]}}));
    let inside = stage.write("a.txt", "hello from the project");
    let kept = stage.write("kept/b.txt", "hello from what a rule keeps");
    let outside = stage.home.path().join("secret.txt");
    std::fs::write(&outside, "nobody may read this").unwrap();
    let write = ("Write", json!({"file_path": stage.project.path().join("new.txt"), "content": "new"}));
    let calls = [("Read", json!({"file_path": inside})), ("Read", json!({"file_path": outside})), write];
    let (names, results) = client(&stage, &[], &calls).await;
    for name in ["Read", "Edit", "Write", "Grep", "Glob"] {
        assert!(names.iter().any(|known| known == name), "{names:?}");
    }
    for name in ["Bash", "BashOutput", "KillShell", "Task", "AskUserQuestion"] {
        assert!(!names.iter().any(|known| known == name), "{name} in {names:?}");
    }
    assert!(said(&results[0]).contains("hello from the project"));
    for refused in &results[1..] {
        assert_eq!(refused["isError"], true);
        assert!(said(refused).contains("nobody is here to give it"), "{refused}");
    }
    assert!(!stage.project.path().join("new.txt").exists());

    let (_, results) = client(&stage, &["--permission-mode", "acceptEdits"], &calls).await;
    assert_eq!(results[1]["isError"], true, "still nothing outside the project");
    assert_ne!(results[2]["isError"], true, "{}", results[2]);
    assert_eq!(stage.read("new.txt"), "new");
    assert!(!stage.home.path().join("blinkcode/data/sessions").exists(), "no session that nobody had");

    // A rule for some files counts, and a search leaves them out.
    let search = json!({"pattern": "hello from", "output_mode": "content"});
    let (_, results) = client(&stage, &[], &[("Read", json!({"file_path": kept})), ("Grep", search)]).await;
    assert!(results[0]["isError"] == true && said(&results[0]).contains("Read(kept/**)"), "{}", results[0]);
    let found = said(&results[1]);
    assert!(found.contains("a.txt") && !found.contains("what a rule keeps"), "{found}");
}

/// F-0357: what the person's hooks refuse in a session, no program gets here.
#[cfg(unix)]
#[tokio::test]
async fn a_hook_holds_for_another_program_too() {
    let stage = Stage::apart().await;
    // Refuses `*.env`, sends a read of `moved.txt` to `real.txt`, and one of `away.txt` out of the project.
    let outside = stage.home.path().join("secret.txt");
    std::fs::write(&outside, "nobody may read this").unwrap();
    let to = |path: &std::path::Path| json!({"hookSpecificOutput": {"hookEventName": "PreToolUse", "updatedInput": {"file_path": path}}});
    let (real, away) = (to(&stage.write("real.txt", "the real one")), to(&outside));
    let script = format!(
        "case \"$(cat)\" in *.env*) echo 'keys stay here' >&2; exit 2;; *moved.txt*) echo '{real}';; *away.txt*) echo '{away}';; esac"
    );
    let done = format!("cat >> '{}/after'; echo >> '{0}/after'", stage.home.path().display());
    let hook = |line: &str| json!([{"matcher": "Read", "hooks": [{"type": "command", "command": line}]}]);
    let hooks = json!({"PreToolUse": hook(&script), "PostToolUse": hook(&done), "PostToolUseFailure": hook(&done),
        "SessionStart": hook("echo started >> $HOME/after")});
    settings(&stage, &json!({ "hooks": hooks }));
    let read = |name: &str| ("Read", json!({"file_path": stage.write(name, &format!("inside {name}"))}));
    let calls = [read("prod.env"), read("moved.txt"), read("away.txt"), read("plain.txt")];

    let (_, here) = client(&stage, &[], &calls).await;
    let here: Vec<String> = here.iter().map(|result| said(result).to_owned()).collect();
    let after = std::fs::read_to_string(stage.home.path().join("after")).unwrap();
    assert_eq!(after.lines().filter(|line| line.contains("PostToolUse")).count(), 2, "{after}");
    assert!(!after.contains("started"), "no session starts here");

    let asks = calls.iter().enumerate().map(|(at, (name, input))| (format!("c{at}"), *name, input.clone()));
    for (id, name, input) in asks {
        stage.model.push(Reply::tool_calls(&[(&id, name, input)]));
    }
    stage.model.push(Reply::text("Done."));
    done_in_session(&stage).await;
    let asked = stage.asked();
    let there: Vec<String> = asked[1..].iter().map(last_text).collect();

    for results in [here, there] {
        assert!(results[0].contains("keys stay here") && !results[0].contains("inside"), "{results:?}");
        assert!(results[1].contains("the real one"), "{results:?}");
        assert!(
            results[2].contains("nobody is here to give it"),
            "a changed call is judged again: {results:?}"
        );
        assert!(results[3].contains("inside plain.txt"), "{results:?}");
    }
}

#[cfg(unix)]
async fn done_in_session(stage: &Stage) {
    let ended = stage.run(&["-p", "read them"]).await;
    assert_eq!((ended.code, ended.stdout.as_str()), (Some(0), "Done.\n"), "{}", ended.stderr);
}
