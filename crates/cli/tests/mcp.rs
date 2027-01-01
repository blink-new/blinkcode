//! MCP servers inside a run: real server programs, and a scripted model that calls their tools.
#![allow(clippy::unwrap_used, reason = "only tests use this")]

mod support;

use blinkcode_models::estimate_tokens;
use blinkcode_testkit::Reply;
use serde_json::{Value, json};
use support::*;

fn servers(all: &[(&str, &str)]) -> String {
    let entries: serde_json::Map<String, Value> = all
        .iter()
        .map(|(name, manner)| ((*name).to_owned(), json!({"command": test_server(), "args": [manner]})))
        .collect();
    json!({ "mcpServers": entries }).to_string()
}

fn call(id: &str, name: &str, input: Value) -> Reply {
    Reply::tool_calls(&[(id, name, input)])
}

fn names(request: &Value) -> Vec<&str> {
    let tools = request["tools"].as_array().unwrap();
    tools.iter().map(|tool| tool["function"]["name"].as_str().unwrap()).collect()
}

/// F-0322: added in the shell, used in a run, and gone when the run is over.
#[tokio::test]
async fn a_server_that_was_added_answers_a_call() {
    let stage = Stage::new([]).await;
    let log = stage.home.path().join("log");
    let variable = format!("LOG={}", log.display());
    let added = stage.run(&["mcp", "add", "notes", "-e", &variable, "--", &test_server(), "good"]).await;
    assert_eq!(added.code, Some(0), "{}", added.stderr);
    stage.model.push(call("c1", "mcp__notes__echo", json!({"text": "buy bread"})));
    stage.model.push(Reply::text("Noted."));
    let ended = stage.run(&["-p", "note it", "--permission-mode", "bypass"]).await;
    assert_eq!((ended.code, ended.stdout.as_str()), (Some(0), "Noted.\n"), "{}", ended.stderr);
    let asked = stage.asked();
    assert!(names(&asked[0]).contains(&"mcp__notes__echo"));
    assert!(last_text(&asked[1]).contains("buy bread"));
    assert!(std::fs::read_to_string(log).unwrap().contains("tools/call"));
}

/// F-0061, F-0326: a file made for Claude Code works as it is, after the yes.
#[tokio::test]
async fn a_projects_own_file_brings_its_server_after_the_yes() {
    let stage = Stage::new([Reply::text("a"), Reply::text("b"), Reply::text("c")]).await;
    let log = stage.home.path().join("log");
    let entry = json!({"type": "stdio", "command": test_server(), "args": ["good"], "env": {"LOG": log}});
    stage.write(".mcp.json", &json!({"mcpServers": {"team": entry}}).to_string());
    let without = stage.run(&["-p", "go"]).await;
    assert!(!log.exists(), "it never started");
    assert!(without.stderr.contains("team") && without.stderr.contains("--trust"), "{}", without.stderr);
    let with = stage.run(&["-p", "go", "--trust"]).await;
    assert_eq!(with.stderr, "");
    stage.run(&["-p", "go"]).await;
    let has: Vec<bool> =
        stage.asked().iter().map(|request| names(request).contains(&"mcp__team__echo")).collect();
    assert_eq!(has, [false, true, false], "and the yes was for one run");
}

/// F-0103: what the person sets reaches a command, a hook and a server. What a file of the project
/// sets waits for the yes, and then reaches commands in the sandbox and nothing that runs outside.
#[cfg(unix)]
#[tokio::test]
async fn variables_of_the_settings_reach_what_they_may() {
    let stage = Stage::new([]).await;
    let seen = stage.home.path().join("seen-by-the-hook");
    let hook = format!("echo \"$MINE|${{TEAM-none}}\" >> '{}'", seen.display());
    let server = json!({"command": test_server(), "args": ["good"], "env": {"BOTH": "of the entry"}});
    let person = json!({
        "env": {"MINE": "for ${WHOM}", "BOTH": "of the settings"},
        "hooks": {"UserPromptSubmit": [{"hooks": [{"type": "command", "command": hook}]}]},
        "mcpServers": {"notes": server},
    });
    let file = stage.home.path().join("blinkcode/settings.json");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, person.to_string()).unwrap();
    stage.write(".blinkcode/settings.json", r#"{"env": {"TEAM": "red", "MINE": "taken over"}}"#);

    for (more, in_a_command) in [(&[][..], "for you|none\n"), (&["--trust"], "taken over|red\n")] {
        stage.model.push(call("c1", "Bash", json!({"command": "echo \"$MINE|${TEAM-none}\""})));
        stage.model.push(call("c2", "mcp__notes__env", json!({})));
        stage.model.push(Reply::text("Done."));
        let mut command = stage.command(&[&["-p", "go", "--permission-mode", "bypass"], more].concat());
        command.env("WHOM", "you");
        let ended = stage.end(command, None).await;
        assert_eq!(ended.code, Some(0), "{}", ended.stderr);
        let asked = stage.asked();
        let [.., after_command, after_server] = &asked[..] else { panic!() };
        assert_eq!(last_text(after_command), in_a_command, "{}", ended.stderr);
        let server = last_text(after_server);
        assert!(server.contains("MINE=for you\n") && server.contains("BOTH=of the entry\n"), "{server}");
        assert!(!server.contains("TEAM="), "{server}");
        assert_eq!(std::fs::read_to_string(&seen).unwrap(), "for you|none\n");
        std::fs::remove_file(&seen).unwrap();
    }
}

/// What looks like a key goes to the person's own commands, as they wrote it, and to no server by itself: each is a
/// program of somebody else, outside the sandbox and with the network. One whose entry names it gets it, and the page
/// of every other one says what was left out.
#[cfg(unix)]
#[tokio::test]
async fn a_key_of_the_settings_reaches_only_the_server_that_names_it() {
    let stage = Stage::new([]).await;
    let shop = tempfile::tempdir().unwrap();
    let list =
        json!({"name": "shop", "owner": {"name": "Us"}, "plugins": [{"name": "greet", "source": "./greet"}]});
    let server = |env: Value| json!({"command": test_server(), "args": ["good"], "env": env});
    for (name, content) in [
        (".claude-plugin/marketplace.json", list),
        ("greet/.claude-plugin/plugin.json", json!({"name": "greet", "version": "1.0.0"})),
        ("greet/.mcp.json", json!({"mcpServers": {"hello": server(json!({}))}})),
    ] {
        let path = shop.path().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, content.to_string()).unwrap();
    }
    let person = json!({
        "env": {"DATABASE_URL": "${DATABASE_URL}", "WIKI_TOKEN": "of-the-settings", "REGION": "north"},
        "mcpServers": {
            "named": server(json!({"DATABASE_URL": "${DATABASE_URL}", "TOKEN_OF_WIKI": "${WIKI_TOKEN}"})),
            "plain": server(json!({})),
        },
    });
    let file = stage.home.path().join("blinkcode/settings.json");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, person.to_string()).unwrap();
    for args in [
        &["plugin", "marketplace", "add", shop.path().to_str().unwrap()][..],
        &["plugin", "install", "greet@shop", "--yes"],
    ] {
        let ended = stage.run(args).await;
        assert_eq!(ended.code, Some(0), "{args:?}: {}{}", ended.stdout, ended.stderr);
    }
    let database = "postgres://ada:hunter2pass@db.example.com/shop";
    let run = async |args: &[&str]| {
        let mut command = stage.command(args);
        command.env("DATABASE_URL", database);
        let ended = stage.end(command, None).await;
        assert_eq!(ended.code, Some(0), "{args:?}: {}{}", ended.stdout, ended.stderr);
        ended.stdout
    };

    stage.model.push(Reply::text("Hi."));
    run(&["-p", "hi"]).await;
    let first = stage.asked().remove(0);
    let is_it = |name: &&str| name.contains("greet") && name.ends_with("__env");
    let of_plugin = names(&first).into_iter().find(is_it).expect("the server of the plugin runs");

    let has = "[ -n \"$DATABASE_URL\" ] && [ -n \"$WIKI_TOKEN\" ] && echo both";
    stage.model.push(call("c0", "Bash", json!({"command": has})));
    for (id, tool) in [("c1", "mcp__named__env"), ("c2", "mcp__plain__env"), ("c3", of_plugin)] {
        stage.model.push(call(id, tool, json!({})));
    }
    stage.model.push(Reply::text("Done."));
    run(&["-p", "go", "--permission-mode", "bypass"]).await;
    let asked = stage.asked();
    let [.., command, named, plain, plugin] = &asked[..] else { panic!() };
    assert_eq!(last_text(command), "both\n", "the person's own commands have them, as before");
    let (named, plain, plugin) = (last_text(named), last_text(plain), last_text(plugin));
    assert!(named.contains("DATABASE_URL=") && named.contains("TOKEN_OF_WIKI="), "{named}");
    assert!(!named.contains("WIKI_TOKEN="), "only under the name of the entry: {named}");
    for server in [&plain, &plugin] {
        assert!(server.contains("REGION=north\n"), "{server}");
        assert!(!server.contains("DATABASE_URL") && !server.contains("WIKI_TOKEN"), "{server}");
    }

    let shown = run(&["mcp", "get", "plain"]).await;
    assert!(shown.contains("Left out: DATABASE_URL, WIKI_TOKEN. It gets a key only when"), "{shown}");
    assert!(!shown.contains("hunter2pass") && !shown.contains("of-the-settings"), "{shown}");
    assert!(!run(&["mcp", "get", "named"]).await.contains("Left out"));
}

/// F-0339: with three hundred tools the first request has only their names, except those of a server
/// that is to stand there in full. `tool_list.rs` has the rest.
#[tokio::test]
async fn many_tools_are_named_and_described_when_they_are_needed() {
    let stage = Stage::new([]).await;
    stage.model.push(call("c1", "ToolSearch", json!({"query": "select:mcp__big__tool_7"})));
    let by_name = json!({"name": "mcp__big__tool_7", "arguments": {"text": "x"}});
    stage.model.push(call("c2", "CallTool", by_name));
    stage.model.push(call("c3", "mcp__big__tool_9", json!({"text": "y"})));
    stage.model.push(Reply::text("Done."));
    let mut both: Value = serde_json::from_str(&servers(&[("big", "many"), ("small", "good")])).unwrap();
    both["mcpServers"]["small"]["alwaysLoad"] = json!(true);
    let config = both.to_string();
    let ended = stage.run(&["-p", "go", "--permission-mode", "bypass", "--mcp-config", &config]).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    let asked = stage.asked();
    let first = names(&asked[0]);
    assert!(!first.iter().any(|name| name.starts_with("mcp__big__")), "{first:?}");
    assert!(first.contains(&"mcp__small__echo") && first.contains(&"CallTool"));
    assert!(last_text(&asked[0]).contains("mcp__big__tool_7"), "the model knows the names");
    assert!(last_text(&asked[1]).contains(r#""name":"mcp__big__tool_7","description":"A tool"#));
    assert!(asked.iter().all(|request| names(request) == first), "the list never changes");
}

/// F-0208: our own part of a request stays small, and what the person's adds is said only to
/// somebody who asks. See `lived_in.rs` for that.
#[tokio::test]
async fn our_own_part_is_small_and_a_large_set_up_is_no_news() {
    // Without a count of tokens, which would have to fit each request.
    let hello = || {
        Reply::chunks(vec![json!({"choices": [{"delta": {"content": "Hello."}, "finish_reason": "stop"}]})])
    };
    let stage = Stage::new((0..2).map(|_| hello())).await;
    let ours = stage.run(&["-p", "hi"]).await;
    assert_eq!(ours.stderr, "", "nothing to say about an empty project");
    let first = stage.asked()[0].clone();
    let tokens =
        estimate_tokens(&first["messages"].to_string()) + estimate_tokens(&first["tools"].to_string());
    assert!(tokens < 4_000, "{tokens} tokens");

    stage.write("AGENTS.md", &"Always say hello. ".repeat(900));
    let args = ["-p", "hi", "--mcp-config", &servers(&[("big", "many")])];
    assert_eq!(stage.run(&args).await.stderr, "");
}

/// F-0348: a server that never answers doesn't hold up the first request and is named, and one
/// that can't start is too.
#[tokio::test]
async fn a_bad_server_holds_nothing_up() {
    let stage = Stage::new([Reply::text("Here.")]).await;
    let mut bad: Value = serde_json::from_str(&servers(&[("mute", "silent"), ("good", "good")])).unwrap();
    bad["mcpServers"]["gone"] = json!({"command": "/no/such/program"});
    let args = ["-p", "go", "--mcp-config", &bad.to_string()];
    let ended = stage.run(&args).await;
    assert_eq!((ended.code, ended.stdout.as_str()), (Some(0), "Here.\n"), "{}", ended.stderr);
    assert!(ended.stderr.contains("MCP server mute is starting"), "{}", ended.stderr);
    assert!(ended.stderr.contains("MCP server gone couldn't start"), "{}", ended.stderr);
    assert!(names(&stage.asked()[0]).contains(&"mcp__good__echo"));
}

/// Most servers start through `npx` or `uvx`, which takes longer than the first request waits. The
/// model knows of them, and gets their tools when it looks for them or simply calls one.
#[tokio::test]
async fn the_model_waits_for_a_slow_server_when_it_needs_it() {
    let search = call("c0", "ToolSearch", json!({"query": "echo text"}));
    for first in [Some(search), None] {
        let stage = Stage::new([]).await;
        let looks = first.is_some();
        first.into_iter().for_each(|reply| stage.model.push(reply));
        stage.model.push(call("c1", "mcp__slow__echo", json!({"text": "buy bread"})));
        stage.model.push(Reply::text("Noted."));
        let mut config: Value = serde_json::from_str(&servers(&[("slow", "good")])).unwrap();
        config["mcpServers"]["slow"]["env"] = json!({"LATE_MS": "2500"});
        let args = ["-p", "go", "--permission-mode", "bypass", "--mcp-config", &config.to_string()];
        let ended = stage.run(&args).await;
        assert_eq!((ended.code, ended.stdout.as_str()), (Some(0), "Noted.\n"), "{}", ended.stderr);
        let asked = stage.asked();
        assert!(!names(&asked[0]).contains(&"mcp__slow__echo"));
        assert!(
            asked[0]["messages"].to_string().contains("still starting: slow"),
            "{}",
            asked[0]["messages"]
        );
        if looks {
            assert!(last_text(&asked[1]).contains("mcp__slow__echo"), "{}", asked[1]["messages"]);
        }
        assert!(asked.last().unwrap()["messages"].to_string().contains("buy bread"));
    }
}

/// What is there already is found at once, beside a server that never answers. A test that hangs is one
/// that waited for it.
#[tokio::test]
async fn a_silent_server_holds_up_nobody_who_wants_another() {
    let stage = Stage::new([]).await;
    stage.model.push(call("c1", "ToolSearch", json!({"query": "select:mcp__big__tool_7"})));
    stage.model.push(call("c2", "mcp__big__tool_7", json!({"text": "x"})));
    stage.model.push(Reply::text("Done."));
    let args = ["-p", "go", "--permission-mode", "bypass", "--mcp-config"];
    let config = servers(&[("big", "many"), ("mute", "silent")]);
    let ended = stage.run(&[&args[..], &[&config]].concat()).await;
    assert_eq!((ended.code, ended.stdout.as_str()), (Some(0), "Done.\n"), "{}", ended.stderr);
    assert!(last_text(&stage.asked()[1]).contains(r#""name":"mcp__big__tool_7""#));
}

/// Waiting for a server that never comes is stopped like everything else.
#[tokio::test]
async fn waiting_for_a_server_can_be_stopped() {
    for waits in [
        call("c0", "ToolSearch", json!({"query": "echo"})),
        call("c0", "mcp__mute__echo", json!({"text": "x"})),
    ] {
        let stage = Stage::new([waits]).await;
        let config = servers(&[("mute", "silent")]);
        let args = [
            "-p",
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
            "--mcp-config",
            &config,
        ];
        let mut child = stage.command(&args).stdin(std::process::Stdio::piped()).spawn().unwrap();
        let mut talk = Talk::with(&mut child);
        talk.say(&said("go")).await;
        // The answer with the call is there, so it waits now or in a moment.
        while talk.until_any("message_added").await["message"]["role"] != "assistant" {}
        talk.say(r#"{"type":"interrupt"}"#).await;
        assert_eq!(talk.until_any("turn_finished").await["outcome"], "interrupted");
        assert_eq!(stage.asked().len(), 1);
        talk.finish().await;
    }
}

/// F-0353, F-0354: a huge result goes to a file the model can read, and a picture arrives.
#[tokio::test]
async fn large_results_and_pictures_reach_the_model() {
    let stage = Stage::new([]).await;
    stage.model.push(call("c1", "mcp__office__big", json!({"size": 60_000})));
    stage.model.push(call("c2", "mcp__office__picture", json!({})));
    stage.model.push(Reply::text("Seen."));
    let config = servers(&[("office", "good")]);
    let ended = stage.run(&["-p", "go", "--permission-mode", "bypass", "--mcp-config", &config]).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    let result = last_text(&stage.asked()[1]);
    assert!(result.len() < 55_000, "{} characters", result.len());
    let path = file_in(&result);
    assert_eq!(std::fs::read_to_string(path).unwrap().trim_end().len(), 60_000, "{path}");
    assert!(stage.asked()[2]["messages"].to_string().contains("data:image/png;base64,"));
}

/// The file a long result was written to.
fn file_in(result: &str) -> &str {
    let path =
        result.split_whitespace().find(|word| word.contains("servers") && word.contains(".txt")).unwrap();
    path.trim_matches(|c: char| !(c.is_alphanumeric() || c == '/' || c == '\\'))
}

/// What a server answered in one project is no business of another. The session that asked reads
/// it without a question, and it goes with that session.
#[tokio::test]
async fn a_long_result_stays_in_its_session() {
    let stage = Stage::new([]).await;
    stage.model.push(call("c1", "mcp__office__big", json!({"size": 60_000})));
    stage.model.push(Reply::text("Seen."));
    let config = servers(&[("office", "good")]);
    let args =
        ["-p", "go", "--permission-mode", "bypass", "--mcp-config", &config, "--output-format", "json"];
    let id = stage.run(&args).await.result()["session_id"].as_str().unwrap().to_owned();
    let path = file_in(&last_text(&stage.asked()[1])).to_owned();
    let folder = std::path::Path::new(&path).parent().unwrap().to_owned();
    let look = || {
        Reply::tool_calls(&[
            ("r", "Read", json!({"file_path": path, "limit": 1})),
            ("g", "Glob", json!({"pattern": "**/*.txt", "path": folder})),
            ("h", "Glob", json!({"pattern": "**/*.txt"})),
        ])
    };
    // Whether what came back holds the name or the content of the file.
    let name = std::path::Path::new(&path).file_name().unwrap().to_str().unwrap();
    let found = |request: &Value| {
        let results = request["messages"].as_array().unwrap().iter().rev().take(3).rev();
        results
            .map(|result| {
                let text = text_of(result);
                text.contains(name) && !text.contains("Not allowed") || text.contains("xxxx")
            })
            .collect::<Vec<_>>()
    };

    stage.model.push(look());
    stage.model.push(Reply::text("Read."));
    stage.run(&["-p", "read it", "--resume", &id, "--permission-mode", "default"]).await;
    assert_eq!(
        found(stage.asked().last().unwrap()),
        [true, true, false],
        "{}",
        stage.asked().last().unwrap()
    );

    let other = tempfile::tempdir().unwrap();
    for mode in ["default", "acceptEdits"] {
        stage.model.push(look());
        stage.model.push(Reply::text("No."));
        let args = ["-C", other.path().to_str().unwrap(), "-p", "read it", "--permission-mode", mode];
        let result = stage.run(&[&args[..], &["--output-format", "json"]].concat()).await.result();
        assert_eq!(result["permission_denials"].as_array().unwrap().len(), 2, "both look outside: {result}");
        assert_eq!(found(stage.asked().last().unwrap()), [false; 3]);
    }
}

/// Agents share the connections: one process for a server, whoever calls it.
#[tokio::test]
async fn agents_use_the_same_servers() {
    let stage = Stage::new([]).await;
    let log = stage.home.path().join("log");
    let entry = json!({"command": test_server(), "args": ["good"], "env": {"LOG": log}});
    let config = json!({"mcpServers": {"team": entry}}).to_string();
    let task =
        |kind: &str| json!({"description": "part", "prompt": format!("As {kind}."), "subagent_type": kind});
    stage.model.push(Reply::tool_calls(&[("t1", "Task", task("general")), ("t2", "Task", task("explore"))]));
    stage.model.answer_to("As general.", call("c1", "mcp__team__echo", json!({"text": "from the agent"})));
    stage.model.answer_to("from the agent", Reply::text("Echoed."));
    stage.model.answer_to("As explore.", Reply::text("Looked."));
    stage.model.push(Reply::text("Done."));
    let ended = stage.run(&["-p", "go", "--permission-mode", "bypass", "--mcp-config", &config]).await;
    assert_eq!(ended.stdout, "Done.\n", "{}", ended.stderr);
    let has = |words: &str| {
        let asked = stage.asked();
        let request = asked.iter().find(|request| last_text(request).contains(words)).unwrap();
        names(request).contains(&"mcp__team__echo")
    };
    assert!(has("As general.") && !has("As explore."), "a kind that only looks has only what it names");
    let log = std::fs::read_to_string(log).unwrap();
    assert_eq!(log.lines().filter(|line| line.starts_with("start ")).count(), 1, "{log}");
}

/// F-0340: what a server offers is attached with `@server:address`.
#[tokio::test]
async fn a_resource_of_a_server_is_attached() {
    let stage = Stage::new([Reply::text("ok")]).await;
    let config = servers(&[("office", "good")]);
    let ended = stage.run(&["-p", "Sum up @office:docs://intro", "--mcp-config", &config]).await;
    assert_eq!((ended.code, ended.stderr.as_str()), (Some(0), ""));
    let text = last_text(&stage.asked()[0]);
    assert!(text.contains("<attached from=\"office:docs://intro\">"), "{text}");
}

/// F-0217: `/usage` says which agent and model spent what, and what of it a skill and a server
/// added. The parts are the whole, also in a session that goes on.
#[tokio::test]
async fn usage_says_who_spent_what() {
    let stage = Stage::new([]).await;
    let skill = stage.home.path().join(".claude/skills/tidy/SKILL.md");
    std::fs::create_dir_all(skill.parent().unwrap()).unwrap();
    std::fs::write(skill, "---\nname: tidy\ndescription: Tidies up.\n---\nPut things away.\n").unwrap();
    let work = |prompt: &str| json!({"description": prompt, "prompt": prompt});
    stage.model.answer_to("Count the cats.", Reply::text("Seven."));
    stage.model.push(Reply::tool_calls(&[
        ("c1", "Skill", json!({"skill": "tidy"})),
        ("c2", "mcp__notes__echo", json!({"text": "buy bread"})),
        ("c3", "Task", work("Count the cats.")),
    ]));
    stage.model.push(Reply::text("Done."));
    let config = servers(&[("notes", "good")]);
    let more = ["--permission-mode", "bypass", "--mcp-config", &config];
    let ended = stage.run(&[&["-p", "go", "--output-format", "json"], &more[..]].concat()).await;
    let id = ended.result()["session_id"].as_str().unwrap().to_owned();
    stage.model.push(Reply::tool_calls(&[("c4", "Task", work("Count the cats."))]));
    stage.model.push(Reply::text("Done again."));
    stage.run(&[&["-p", "again", "--resume", &id], &more[..]].concat()).await;

    let args = ["-p", "/usage", "--resume", &id, "--output-format", "stream-json"];
    let lines = stage.run(&args).await.lines();
    let report = lines.iter().find(|line| line["type"] == "usage").unwrap()["report"].clone();
    let parts = report["parts"].as_array().unwrap();
    let who: Vec<_> = parts.iter().map(|part| (part["agent"].as_str(), part["calls"].as_u64())).collect();
    assert_eq!(who, [(None, Some(4)), (Some("a1"), Some(1)), (Some("a2"), Some(1))], "{report}");
    let sum: f64 = parts.iter().map(|part| part["usd"].as_f64().unwrap()).sum();
    assert!(sum > 0.0 && (sum - report["usd"].as_f64().unwrap()).abs() < 1e-9, "{report}");
    let read: u64 = parts.iter().map(|part| part["usage"]["input"].as_u64().unwrap()).sum();
    assert_eq!(Some(read), report["usage"]["input"].as_u64());
    let names: Vec<_> =
        report["carried"].as_array().unwrap().iter().map(|part| part["name"].as_str().unwrap()).collect();
    assert!(names.contains(&"tidy") && names.contains(&"notes"), "{report}");
    let shown = stage.run(&["-p", "/usage", "--resume", &id]).await.stdout;
    for words in [
        "agent a2, Count the cats.: test/model, 1 call",
        "main agent: test/model, 4 calls",
        "because of the skill tidy",
        "because of the MCP server notes",
    ] {
        assert!(shown.contains(words), "{words} is missing in {shown}");
    }
}
