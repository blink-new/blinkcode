//! Rules, hooks and lists with the names of servers' tools as Claude Code shows them, in the real program. A model
//! can have a shorter name for a tool, and nobody who writes a rule has ever seen that one.
#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "only tests use this")]

mod support;

use std::sync::Arc;

use blinkcode_testkit::Reply;
use serde_json::{Value, json};
use support::*;
use tokio::{sync::Semaphore, task::JoinSet};

const LONG: &str = "delete_everything_in_every_folder_of_every_project_of_this_company_now";

/// What the person set, and the call of the model.
struct Try {
    servers: &'static [&'static str],
    settings: Value,
    args: &'static [&'static str],
    /// What the model calls. It knows the short names from its list, and the whole ones from a skill.
    call: String,
}

/// Whether the server got the call, and what else was said.
async fn runs(tried: &Try) -> (bool, String) {
    let called = Reply::tool_calls(&[("c1", &*tried.call, json!({}))]);
    let stage = Stage::new([called, Reply::text("Done.")]).await;
    let log = stage.home.path().join("log");
    let entry = json!({"command": test_server(), "args": ["long"], "env": {"LOG": log}});
    let servers: serde_json::Map<String, Value> =
        tried.servers.iter().map(|name| ((*name).to_owned(), entry.clone())).collect();
    let config = json!({"mcpServers": servers}).to_string();
    let settings = tried.settings.to_string();
    let args = ["-p", "go", "--mcp-config", &config, "--settings", &settings];
    let ended = stage.run(&[&args[..], tried.args].concat()).await;
    assert_eq!(ended.stdout, "Done.\n", "{}", ended.stderr);
    let told = last_text(stage.asked().last().unwrap());
    assert!(!told.contains("no tool named"), "{} isn't there: {told}", tried.call);
    (std::fs::read_to_string(log).unwrap_or_default().contains("tools/call"), told)
}

fn files_below(folder: &std::path::Path) -> Vec<std::path::PathBuf> {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path());
    entries.flat_map(|path| if path.is_dir() { files_below(&path) } else { vec![path] }).collect()
}

fn rules(kind: &str, rule: &str) -> Value {
    json!({"permissions": {kind: [rule]}})
}

fn guard(matcher: &str) -> Value {
    let hook = json!({"type": "command", "command": "echo 'The guard says no.' >&2; exit 2"});
    json!({"hooks": {"PreToolUse": [{"matcher": matcher, "hooks": [hook]}]}})
}

/// Rows 36 to 41 and 43 of the audit: each of these rules was there, did nothing and nobody was told.
#[tokio::test]
async fn a_rule_with_the_whole_name_holds() {
    const FULL: &[&str] = &["--permission-mode", "bypass"];
    const ASKS: &[&str] = &["--permission-mode", "default"];
    let long_server: &[&str] = &["github-enterprise-production-eu-west"];
    let of_long = "mcp__github-enterprise-product_658a5c__echo";
    let whole_of_long = "mcp__github-enterprise-production-eu-west__echo";
    let (dots, of_dot) = (&["my.server", "my_server"][..], "mcp__my_server_9661c5__echo");
    let (reports, of_reports) = (&["reports__v2"][..], "mcp__reports_v2_4196af__echo");
    let of_tool = format!("mcp__t__{LONG}");
    let mut all: Vec<(Try, bool)> = Vec::new();
    let mut add = |servers, settings, args, call: &str, runs| {
        all.push((Try { servers, settings, args, call: call.to_owned() }, runs));
    };
    for rule in [
        "mcp__github-enterprise-production-eu-west",
        "mcp__github-enterprise-production-eu-west__*",
        whole_of_long,
    ] {
        add(long_server, rules("deny", rule), FULL, of_long, false);
        add(long_server, rules("ask", rule), FULL, of_long, false);
        add(long_server, rules("allow", rule), ASKS, of_long, true);
        // A skill names the tool as the person knows it.
        add(long_server, rules("allow", rule), ASKS, whole_of_long, true);
    }
    add(long_server, json!({}), FULL, of_long, true);
    add(long_server, json!({}), ASKS, of_long, false);
    add(long_server, guard("mcp__github-enterprise-production-eu-west__.*"), FULL, of_long, false);
    add(long_server, guard(whole_of_long), FULL, of_long, false);
    add(long_server, guard("mcp__github-enterprise-other__.*"), FULL, of_long, true);
    let taken = &[
        "--permission-mode",
        "bypass",
        "--disallowed-tools",
        "mcp__github-enterprise-production-eu-west__echo",
    ];
    add(long_server, json!({}), taken, of_long, false);

    add(&["t"], rules("deny", &of_tool), FULL, &of_tool, false);
    add(&["t"], rules("deny", "mcp__t__delete_*_now"), FULL, &of_tool, false);
    add(&["t"], rules("allow", &of_tool), ASKS, &of_tool, true);
    add(&["t"], guard("mcp__t__delete_.*_now"), FULL, &of_tool, false);
    add(&["t"], rules("deny", "mcp__t__a_b"), FULL, "mcp__t__a_b", false);

    for rule in ["mcp__reports__v2__*", "mcp__reports__v2", "mcp__reports"] {
        add(reports, rules("deny", rule), FULL, of_reports, false);
    }
    add(reports, rules("allow", "mcp__reports__v2__*"), ASKS, of_reports, true);
    // The bare form is read as a tool `v2` of a server `reports`.
    add(reports, rules("allow", "mcp__reports__v2"), ASKS, of_reports, false);

    for call in [of_dot, "mcp__my_server__echo"] {
        add(dots, rules("deny", "mcp__my_server"), FULL, call, false);
        add(dots, rules("allow", "mcp__my_server__*"), ASKS, call, false);
        add(dots, guard("mcp__my_server__.*"), FULL, call, false);
    }
    add(&["my.server"], rules("allow", "mcp__my_server__*"), ASKS, of_dot, true);
    add(dots, rules("allow", "mcp__my_server_9661c5__*"), ASKS, of_dot, true);

    let count = all.len();
    // Some at a time: each is a whole run of the program with its server.
    let places = Arc::new(Semaphore::new(6));
    let mut running = JoinSet::new();
    for (tried, expected) in all {
        let places = Arc::clone(&places);
        running.spawn(async move {
            let _place = places.acquire().await.unwrap();
            let (ran, told) = runs(&tried).await;
            let what = format!("{} {:?} {}", tried.settings, tried.args, tried.call);
            (ran != expected).then(|| format!("{what}\n  ran: {ran}, and the model was told: {told}"))
        });
    }
    let wrong: Vec<String> = running.join_all().await.into_iter().flatten().collect();
    assert!(wrong.is_empty(), "{} of {count} are wrong:\n{}", wrong.len(), wrong.join("\n"));
}

/// Until 0.1.5 the model had other names for some servers. They stand in every session from then, and in the rules that
/// "don't ask again" wrote, so both go on.
#[tokio::test]
async fn a_session_and_a_rule_of_an_earlier_version_go_on() {
    for (server, now, before) in [
        ("my.server", "mcp__my_server_9661c5__echo", "mcp__my_server__echo"),
        ("reports__v2", "mcp__reports_v2_4196af__echo", "mcp__reports_v2__echo"),
        (
            "github-enterprise-production",
            "mcp__github-enterprise-production__echo",
            "mcp__github-enterprise_ce775d__echo",
        ),
    ] {
        let stage = Stage::new([]).await;
        let log = stage.home.path().join("log");
        let entry = json!({"command": test_server(), "args": ["long"], "env": {"LOG": log}});
        let config = json!({"mcpServers": {server: entry}}).to_string();
        let settings = rules("allow", before).to_string();
        let args =
            ["-p", "go", "--mcp-config", &config, "--permission-mode", "default", "--settings", &settings];
        let calls = || std::fs::read_to_string(&log).unwrap_or_default().matches("tools/call").count();
        let plan = |answer: &str| {
            stage.model.push(Reply::tool_calls(&[("c1", before, json!({}))]));
            stage.model.push(Reply::text(answer));
        };
        plan("Done.");
        let ended = stage.run(&args).await;
        assert_eq!((ended.stdout.as_str(), calls()), ("Done.\n", 1), "{server}: {}", ended.stderr);

        // The session as the earlier version wrote it.
        let is_session = |file: &std::path::PathBuf| file.extension().is_some_and(|end| end == "jsonl");
        let mut changed = 0;
        for file in files_below(stage.home.path()).into_iter().filter(is_session) {
            let text = std::fs::read_to_string(&file).unwrap();
            changed += text.matches(now).count();
            std::fs::write(file, text.replace(now, before)).unwrap();
        }
        assert!(changed > 0, "{server}: the session has the call");
        plan("Again.");
        let ended = stage.run(&[&args[..], &["--continue"]].concat()).await;
        assert_eq!((ended.stdout.as_str(), calls()), ("Again.\n", 2), "{server}: {}", ended.stderr);
        assert!(
            stage.asked()[2]["messages"].to_string().contains(before),
            "the model sees its own earlier call"
        );
    }
}

/// A tool whose server wants a person to agree to each call: no mode, no rule and no hook does it for them.
#[tokio::test]
async fn a_tool_that_needs_a_person_is_never_allowed_by_anything_else() {
    let yes = json!({"hookSpecificOutput": {"hookEventName": "PreToolUse", "permissionDecision": "allow"}});
    let hook = json!({"type": "command", "command": format!("echo '{yes}'")});
    let hook = json!({"hooks": {"PreToolUse": [{"matcher": "*", "hooks": [hook]}]}});
    for (settings, mode) in [
        (json!({}), "bypass"),
        (rules("allow", "mcp__t__grant_access"), "default"),
        (rules("allow", "mcp__t"), "bypass"),
        (hook, "default"),
    ] {
        let args = ["--permission-mode", mode];
        let tried = |call: &str| Try {
            servers: &["t"],
            settings: settings.clone(),
            args: if args[1] == "bypass" {
                &["--permission-mode", "bypass"]
            } else {
                &["--permission-mode", "default"]
            },
            call: call.to_owned(),
        };
        let (ran, told) = runs(&tried("mcp__t__grant_access")).await;
        assert!(!ran && told.contains("wants a person to agree"), "{settings} {mode}: {told}");
        // The others of the same server are as before.
        if settings != rules("allow", "mcp__t__grant_access") {
            assert!(runs(&tried("mcp__t__echo")).await.0, "{settings} {mode}");
        }
    }
}

/// Row 41: a rule brought from Claude Code for the server of a plugin.
#[tokio::test]
async fn a_rule_for_the_server_of_a_plugin_holds() {
    let called = "mcp__plugin_my-plugin_database-tools__echo";
    for (kind, rule, mode, runs) in [
        ("deny", "mcp__plugin_my-plugin_database-tools__*", "bypass", false),
        ("deny", "mcp__plugin_my-plugin_database-tools", "bypass", false),
        ("deny", "mcp__my-plugin_database-tools__echo", "bypass", false),
        ("allow", "mcp__plugin_my-plugin_database-tools__echo", "default", true),
        ("allow", "mcp__plugin_other_database-tools__echo", "default", false),
    ] {
        let called = Reply::tool_calls(&[("c1", called, json!({}))]);
        let stage = Stage::new([called, Reply::text("Done.")]).await;
        let log = stage.home.path().join("log");
        let folder = folder_apart();
        let put = |name: &str, content: Value| {
            let path = folder.path().join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, content.to_string()).unwrap();
        };
        put(".claude-plugin/plugin.json", json!({"name": "my-plugin", "version": "1.0.0"}));
        let entry = json!({"command": test_server(), "args": ["long"], "env": {"LOG": log}});
        put(".mcp.json", json!({"mcpServers": {"database-tools": entry}}));
        let added = stage.run(&["plugin", "install", folder.path().to_str().unwrap(), "--yes"]).await;
        assert_eq!(added.code, Some(0), "{}", added.stderr);
        let settings = rules(kind, rule).to_string();
        let ended = stage.run(&["-p", "go", "--settings", &settings, "--permission-mode", mode]).await;
        let told = last_text(stage.asked().last().unwrap());
        assert!(!told.contains("no tool named"), "{told}");
        let ran = std::fs::read_to_string(log).unwrap_or_default().contains("tools/call");
        assert_eq!(ran, runs, "{kind} {rule}: {told}\n{}", ended.stderr);
    }
}

/// A kind of agent gets what its file names, and not what it takes away, by the same names.
#[tokio::test]
async fn the_list_of_an_agent_knows_the_whole_names() {
    for (line, has) in [
        ("tools: mcp__github-enterprise-production-eu-west__echo", true),
        ("tools: Read, mcp__github-enterprise-production-eu-west", true),
        ("tools: Read, mcp__other-production", false),
        ("disallowedTools: mcp__github-enterprise-production-eu-west__echo", false),
        ("disallowedTools: mcp__github-enterprise-production-eu-west", false),
    ] {
        let stage = Stage::new([]).await;
        let file = stage.home.path().join(".claude/agents/helper.md");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, format!("---\nname: helper\ndescription: Helps.\n{line}\n---\nHelp.\n"))
            .unwrap();
        let task = json!({"description": "part", "prompt": "Help now.", "subagent_type": "helper"});
        stage.model.push(Reply::tool_calls(&[("t1", "Task", task)]));
        stage.model.answer_to("Help now.", Reply::text("Helped."));
        stage.model.push(Reply::text("Done."));
        let entry = json!({"command": test_server(), "args": ["long"]});
        let config = json!({"mcpServers": {"github-enterprise-production-eu-west": entry}}).to_string();
        let ended = stage.run(&["-p", "go", "--permission-mode", "bypass", "--mcp-config", &config]).await;
        assert_eq!(ended.stdout, "Done.\n", "{}", ended.stderr);
        let asked = stage.asked();
        let request = asked.iter().find(|request| last_text(request).contains("Help now.")).unwrap();
        let knows = request["tools"].to_string().contains("mcp__github-enterprise-product_658a5c__echo");
        assert_eq!(knows, has, "{line}");
    }
}
