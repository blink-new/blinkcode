//! The examples of Claude Code's own page on permissions, https://code.claude.com/docs/en/permissions.md, one row
//! for each. People bring rules that were written by that page, so the page is the list, and not our idea of it.
#![allow(clippy::unwrap_used, reason = "only tests use this")]

mod common;

use std::path::PathBuf;

use blinkcode_config::{
    Behavior::{self, Allow as Allows, Ask as Asks, Deny as Denies},
    Level, Origin,
};
use blinkcode_permissions::{
    Action::{self, Allow, Ask, Deny},
    Call, Evaluation, RuleSet,
};
use blinkcode_protocol::{
    Access, AnsweredBy, McpName,
    PermissionMode::{self, Bypass, Default},
};
use common::World;
use serde_json::{Value, json};

/// A tool of a server: how the server is configured, what the server calls the tool, and the name a model has for it.
struct OfServer(McpName, String);

fn of(server: &str, tool: &str, called: &str) -> OfServer {
    OfServer(McpName::new(server, tool), called.to_owned())
}

fn plain(server: &str, tool: &str) -> OfServer {
    of(server, tool, &format!("mcp__{server}__{tool}"))
}

fn asked(
    world: &World,
    rules: &RuleSet,
    OfServer(name, called): &OfServer,
    mode: PermissionMode,
) -> Evaluation {
    let access = Access::Mcp(name.clone());
    world.engine(rules.clone(), false).decide(&Call {
        tool: called,
        input: &Value::Null,
        access: &access,
        mode,
    })
}

/// "Tool name wildcards" and "MCP".
#[test]
fn rules_for_tools_of_servers() {
    let world = World::new();
    let puppeteer = || plain("puppeteer", "puppeteer_navigate");
    let dot = || of("my.server", "ask", "mcp__my_server_9661c5__ask");
    let reports = || of("reports__v2", "ask", "mcp__reports_v2_4196af__ask");
    let of_plugin = || {
        let name = McpName { of_plugin: true, ..McpName::new("my-plugin:database-tools", "ask") };
        OfServer(name, "mcp__my-plugin_databas_767275__ask".into())
    };
    let examples: Vec<(Behavior, &str, OfServer, Action)> = vec![
        (Denies, "*", puppeteer(), Deny),
        (Denies, "mcp__*", puppeteer(), Deny),
        (Allows, "mcp__puppeteer__*", puppeteer(), Allow),
        (Allows, "mcp__github__get_*", plain("github", "get_issue"), Allow),
        (Allows, "mcp__github__get_*", plain("github", "delete_issue"), Ask),
        (Allows, "mcp__*", puppeteer(), Ask),
        (Allows, "mcp__puppeteer", puppeteer(), Allow),
        (Allows, "mcp__puppeteer__puppeteer_navigate", puppeteer(), Allow),
        (Allows, "mcp__puppeteer__puppeteer_navigate", plain("puppeteer", "puppeteer_click"), Ask),
        (Allows, "mcp__my_server__*", dot(), Allow),
        (Denies, "mcp__my_server__*", dot(), Deny),
        (Allows, "mcp__plugin_my-plugin_database-tools__*", of_plugin(), Allow),
        (Denies, "mcp__plugin_my-plugin_database-tools__*", of_plugin(), Deny),
        (Allows, "mcp__reports__v2__*", reports(), Allow),
        (Allows, "mcp__reports__v2", reports(), Ask),
        (Allows, "mcp__reports", reports(), Ask),
        (Denies, "mcp__reports__v2", reports(), Deny),
        (Denies, "mcp__reports", reports(), Deny),
        (Asks, "mcp__reports__v2", reports(), Ask),
        (Asks, "mcp__reports", reports(), Ask),
        (Denies, "mcp__reports__summary", plain("reports", "summary"), Deny),
        (Denies, "mcp__reports__summary", reports(), Ask),
        // "Limit file access through MCP servers"
        (Denies, "mcp__*__read_file", plain("files", "read_file"), Deny),
        (Denies, "mcp__*__read_file", plain("files", "list_files"), Ask),
    ];
    for (behavior, rule, tool, expected) in examples {
        let rules = RuleSet::new().with(behavior, rule);
        let got = asked(&world, &rules, &tool, Default).action;
        assert_eq!(got, expected, "{behavior:?} {rule} for {}", tool.1);
        // With full access only a rule can refuse or ask.
        let by_rule = behavior != Allows && asked(&world, &rules, &tool, Bypass).action == expected;
        assert!(behavior == Allows || by_rule || expected == Ask, "{behavior:?} {rule} in full access");
    }
}

/// What is offered when somebody doesn't want to be asked again is what the page says to write.
#[test]
fn the_rule_that_is_offered_has_the_whole_name() {
    let world = World::new();
    let offered = |tool: &OfServer| {
        let offer = asked(&world, &RuleSet::new(), tool, Default).offer;
        offer.map(|offer| offer.rule)
    };
    let dot = of("my.server", "ask", "mcp__my_server_9661c5__ask");
    assert_eq!(offered(&dot).as_deref(), Some("mcp__my_server__ask"));
    let shared = |OfServer(name, called): OfServer| OfServer(McpName { is_shared: true, ..name }, called);
    assert_eq!(offered(&shared(dot)).as_deref(), Some("mcp__my_server_9661c5__ask"));
    assert_eq!(offered(&shared(plain("my_server", "ask"))), None, "it would be one for `my.server`, too");
}

/// "An unanchored allow glob such as `"*"`, `"B*"`, or `"mcp__*"` is skipped and doesn't auto-approve anything." Then
/// somebody has to hear of it.
#[test]
fn a_permission_with_a_star_for_the_tool_is_none_and_says_so() {
    let world = World::new();
    for (rule, is_told) in [
        ("*", true),
        ("B*", true),
        ("W*", true),
        ("mcp__*", true),
        ("mcp__git*", true),
        ("mcp__g*__get_a", true),
        ("mcp__github__*", false),
        ("mcp__github", false),
        ("Bash(*)", false),
    ] {
        let rules = RuleSet::new().with(Allows, rule);
        let told: Vec<&str> = rules.problems().iter().map(|problem| problem.message.as_str()).collect();
        assert_eq!(told.len(), usize::from(is_told), "{rule}: {told:?}");
        assert!(!is_told || told[0].contains("allows nothing"), "{told:?}");
        assert!(!rules.careful() && RuleSet::new().with(Denies, rule).problems().is_empty());
        if is_told {
            let ran = world.run(&world.engine(rules.clone(), false), Default, "make").action;
            let called = asked(&world, &rules, &plain("github", "get_a"), Default).action;
            assert_eq!((ran, called), (Ask, Ask), "{rule}");
        }
    }
}

/// A rule for a tool of Claude Code that isn't here, with brackets or without. It is said, and not one call more is
/// asked about: with full access that would be the end of it.
#[test]
fn a_rule_for_a_tool_that_is_not_here_is_said_and_no_more() {
    let world = World::new();
    for tool in [
        "Cd(~/private/**)",
        "Monitor(curl *)",
        "SendMessage(x)",
        "Workflow(x)",
        "Artifact(x)",
        "CronCreate(x)",
        "EnterWorktree(x)",
        "LSP(x)",
        "REPL(x)",
        "REPL",
        "LSP",
        "PushNotification(x)",
        "propose_skills(x)",
        "Frobnicate(x)",
        "Frobnicate",
    ] {
        for behavior in [Denies, Asks, Allows] {
            let rules = RuleSet::new().with(behavior, tool);
            let told: Vec<_> =
                rules.problems().iter().map(|problem| (&problem.message, &problem.no_tool)).collect();
            let name = tool.split('(').next().unwrap();
            assert!(
                told.len() == 1 && told[0].0.contains(&format!("no tool `{name}` here")),
                "{behavior:?} {tool}: {told:?}"
            );
            // With brackets a permission was for some calls. It never becomes one for all of them.
            let is_kept = rules.rules().iter().any(|rule| rule.behavior == Allows);
            assert_eq!(is_kept, behavior == Allows && !tool.contains('('), "{tool}");
            assert!(!rules.careful(), "{behavior:?} {tool}");
            assert_eq!(world.run(&world.engine(rules.clone(), true), Bypass, "make").action, Allow, "{tool}");
            assert_eq!(asked(&world, &rules, &plain("files", "read"), Bypass).action, Allow, "{tool}");
        }
    }
    // With a star it can be a tool of a server that comes later.
    for (rule, is_told) in
        [("Cron*", true), ("Foo*", true), ("W*", false), ("*", false), ("*_delete", false), ("m*", false)]
    {
        assert_eq!(RuleSet::new().with(Denies, rule).problems().len(), usize::from(is_told), "{rule}");
    }
    // A slip of the pen still counts as what was meant.
    for (written, meant) in
        [("Bsh(make)", "Bash(make)"), ("WebSearch(x)", "WebSearch"), ("Reda(.env)", "Read(.env)")]
    {
        let rules = RuleSet::new().with(Denies, written);
        assert_eq!(rules.problems()[0].suggestion.as_deref(), Some(meant), "{written}");
        assert!(!rules.careful() && rules.rules().len() == 1, "{written}");
    }
}

/// A rule for the tool `Cd` names the one that does protect the folder, and that one holds for what a command reads there.
#[test]
fn what_protects_a_folder_instead_of_a_rule_for_cd() {
    let world = World::new();
    let told = RuleSet::new().with(Denies, "Cd(~/private/**)").problems()[0].message.clone();
    assert!(told.contains("`Read(~/private/**)` and `Edit(~/private/**)` do that"), "{told}");
    let folder = world.home.join("private");
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(folder.join("a.txt"), "x").unwrap();
    let rules = RuleSet::new().with(Denies, "Read(~/private/**)").with(Denies, "Edit(~/private/**)");
    let engine = world.engine(rules, true);
    // Without quotes Bash takes each `\` away, so on Windows a path is written with `/`.
    let there = folder.display().to_string().replace(r"\\?\", "").replace('\\', "/");
    for line in [
        format!("cd {there} && cat a.txt"),
        format!("cd {there}; cat a.txt"),
        format!("(cd {there} && cat ./a.txt)"),
        format!("cd {there} && echo x > a.txt"),
        format!("cat {there}/a.txt"),
    ] {
        assert_eq!(world.run(&engine, Bypass, &line).action, Deny, "{line}");
    }
    // A command that stands there already, as after a `cd` of its own.
    assert_eq!(world.run_in(&engine, Bypass, "cat a.txt", &folder).action, Deny);
}

/// The folder of the person's settings can be a link, as with everybody who keeps them in a repository.
#[cfg(unix)]
#[test]
fn a_path_begins_behind_the_link_to_the_settings() {
    let world = World::new();
    let (kept, link) = (world.out.join("dotfiles/mine"), world.home.join("mine"));
    std::fs::create_dir_all(kept.join("hooks")).unwrap();
    std::os::unix::fs::symlink(&kept, &link).unwrap();
    for (behavior, expected) in [(Denies, Deny), (Allows, Allow)] {
        let mut rules = RuleSet::new();
        rules.add(
            behavior,
            "Edit(/hooks/**)",
            Origin { level: Level::User, file: link.join("settings.json"), line: 1 },
        );
        let engine = world.engine(rules, false);
        for folder in [&link, &kept] {
            let access = Access::Write { paths: vec![folder.join("hooks/a.sh")] };
            let call = Call { tool: "Write", input: &Value::Null, access: &access, mode: Default };
            assert_eq!(engine.decide(&call).action, expected, "{behavior:?} {}", folder.display());
        }
    }
}

/// "Where a pattern anchors": the same rule means another folder in another file.
#[test]
fn where_a_path_begins_depends_on_the_file() {
    let world = World::new();
    let change = |behavior: Behavior, rule: &str, level: Level, file: PathBuf, path: PathBuf| {
        let mut rules = RuleSet::new();
        rules.add(behavior, rule, Origin { level, file, line: 1 });
        let access = Access::Write { paths: vec![path] };
        let call = Call { tool: "Write", input: &Value::Null, access: &access, mode: Default };
        world.engine(rules, false).decide(&call).action
    };
    let (of_claude, of_project) = (".claude/settings.json", ".claude/settings.local.json");
    for (level, file, path, opens) in [
        (Level::Project, world.root.join(of_claude), world.root.join("src/main.rs"), true),
        (Level::ProjectLocal, world.root.join(of_project), world.root.join("src/main.rs"), true),
        (Level::User, world.home.join(of_claude), world.root.join("src/main.rs"), false),
        (Level::User, world.home.join("own/settings.json"), world.home.join("own/src/main.rs"), true),
        (Level::CommandLine, world.out.join("more.json"), world.out.join("src/main.rs"), true),
        (Level::CommandLine, world.out.join("more.json"), world.root.join("src/main.rs"), false),
        (Level::CommandLine, PathBuf::new(), world.root.join("src/main.rs"), true),
    ] {
        let got = change(Allows, "Edit(/src/**)", level, file.clone(), path.clone());
        assert_eq!(got == Allow, opens, "{} for {}", file.display(), path.display());
        let told = {
            let mut rules = RuleSet::new();
            rules.add(Allows, "Edit(/src/**)", Origin { level, file: file.clone(), line: 1 });
            rules.problems().iter().map(|problem| problem.message.clone()).collect::<String>()
        };
        let is_own = level != Level::Project && level != Level::ProjectLocal && file.is_absolute();
        assert_eq!(told.contains("Write `Edit(src/**)` for a folder in each project."), is_own, "{told}");
        // A refusal also holds where somebody may have meant it.
        assert_eq!(change(Denies, "Edit(/src/**)", level, file, path.clone()), Deny, "{}", path.display());
    }
}

fn with(world: &World, rules: &RuleSet, tool: &str, input: &Value, mode: PermissionMode) -> Action {
    let access = match tool {
        "Bash" => Access::Execute {
            command: input["command"].as_str().unwrap_or("ls").to_owned(),
            cwd: world.root.clone(),
            unconfined_reason: input["unconfined_reason"].as_str().map(str::to_owned),
            hosts: Vec::new(),
        },
        "Read" | "Grep" => Access::Read { paths: vec![world.root.join("src/main.rs")] },
        "Edit" | "Write" | "NotebookEdit" => Access::Write { paths: vec![world.root.join("src/main.rs")] },
        _ => Access::None,
    };
    world.engine(rules.clone(), true).decide(&Call { tool, input, access: &access, mode }).action
}

/// "Match by input parameter". The names of the parameters are those of our tools.
#[test]
fn rules_for_one_parameter() {
    let world = World::new();
    for (rule, tool, input, holds) in [
        ("Agent(model:opus)", "Task", json!({"model": "opus"}), true),
        ("Agent(model:opus)", "Task", json!({"model": "claude-opus-5-6"}), false),
        ("Agent(model:opus)", "Task", json!({}), false),
        ("Agent(model:*)", "Task", json!({"model": "x"}), true),
        ("Agent(model:*)", "Task", json!({}), false),
        ("Agent(isolation:worktree)", "Task", json!({"isolation": "worktree"}), true),
        ("Agent(isolation:*)", "Task", json!({"isolation": "worktree"}), true),
        ("Bash(run_in_background:true)", "Bash", json!({"command": "ls", "run_in_background": true}), true),
        ("Bash(run_in_background : true)", "Bash", json!({"command": "ls", "run_in_background": true}), true),
        ("Bash(run_in_background:true)", "Bash", json!({"command": "ls"}), false),
        ("Bash(timeout:5)", "Bash", json!({"command": "ls", "timeout": 5}), true),
        ("Bash(timeout:*)", "Bash", json!({"command": "ls", "timeout": 5}), true),
        ("Bash(timeout:*)", "Bash", json!({"command": "timeout 5 ls"}), true),
        ("Bash(timeout:*)", "Bash", json!({"command": "ls"}), false),
        (
            "Bash(dangerouslyDisableSandbox:true)",
            "Bash",
            json!({"command": "ls", "unconfined_reason": "x"}),
            true,
        ),
        ("Bash(dangerouslyDisableSandbox:true)", "Bash", json!({"command": "ls"}), false),
        ("Read(limit:5)", "Read", json!({"limit": 5}), true),
        ("Read(limit:5)", "Read", json!({"limit": 50}), false),
        ("Grep(output_mode:content)", "Grep", json!({"output_mode": "content"}), true),
        ("Edit(replace_all:true)", "Edit", json!({"replace_all": true}), true),
        ("Edit(replace_all:true)", "Edit", json!({"replace_all": false}), false),
        ("Write(content:*KEY*)", "Write", json!({"content": "A_KEY=1"}), true),
        ("NotebookEdit(edit_mode:delete)", "NotebookEdit", json!({"edit_mode": "delete"}), true),
        ("Skill(skill:deploy)", "Skill", json!({"skill": "deploy"}), true),
        ("Skill(skill:deploy)", "Skill", json!({"skill": "/deploy"}), true),
        ("Skill(skill:deploy)", "Skill", json!({"skill": "other"}), false),
        ("Agent(subagent_type:Explore)", "Task", json!({"subagent_type": "explore"}), true),
        // A name with a colon is the one of a plugin.
        ("Agent(shop:critic)", "Task", json!({"subagent_type": "shop:critic"}), true),
        ("Skill(shop:deploy)", "Skill", json!({"skill": "shop:deploy"}), true),
    ] {
        for (behavior, expected) in [(Denies, Deny), (Asks, Ask)] {
            let rules = RuleSet::new().with(behavior, rule);
            assert!(rules.problems().is_empty(), "{rule}: {:?}", rules.problems());
            let got = with(&world, &rules, tool, &input, Bypass);
            assert_eq!(got == expected, holds, "{behavior:?} {rule} for {input}: {got:?}");
        }
        // "An allow rule for one parameter value wouldn't establish that the call is safe overall."
        let is_name =
            ["Skill(", "Agent(s"].iter().any(|start| rule.starts_with(start)) || rule.ends_with(":*)");
        let allowed = RuleSet::new().with(Allows, rule);
        assert!(is_name || allowed.rules().is_empty() && allowed.problems().len() == 1, "{rule}");
    }
}

/// "You can't match a tool's primary content field this way." Such a refusal counts as the rule that was meant, and the
/// start says so.
#[test]
fn what_a_tool_is_for_is_never_compared_as_a_text() {
    for (written, meant) in [
        ("Bash(command:rm *)", "Bash(rm *)"),
        ("Read(file_path:./.env)", "Read(./.env)"),
        ("Read(path:./.env)", "Read(./.env)"),
        ("Edit(file_path:src/**)", "Edit(src/**)"),
        ("Grep(path:secrets/**)", "Grep(secrets/**)"),
        ("NotebookEdit(notebook_path:a.ipynb)", "NotebookEdit(a.ipynb)"),
    ] {
        let rules = RuleSet::new().with(Denies, written);
        let told = &rules.problems()[0];
        assert_eq!(told.suggestion.as_deref(), Some(meant), "{written}: {}", told.message);
        assert!(!rules.careful() && rules.rules().len() == 1, "{written}");
        assert!(RuleSet::new().with(Allows, written).rules().is_empty(), "{written}");
    }
    let nothing = RuleSet::new().with(Denies, "TodoWrite(colour:red)");
    assert!(nothing.problems()[0].message.contains("has no parameter `colour`") && !nothing.careful());
}

/// "Match a parameter on an MCP tool".
#[test]
fn rules_for_one_parameter_of_a_servers_tool() {
    let world = World::new();
    let tool = plain("github", "create_pull_request");
    let rule = "mcp__github__create_pull_request(repo:acme-private*)";
    for (rule, input, holds) in [
        (rule, json!({"repo": "acme-private-site"}), true),
        (rule, json!({"repo": "acme-public"}), false),
        (rule, json!({}), false),
        (rule, json!({"repo": null}), false),
        (rule, json!({"REPO": "ACME-Private"}), true),
        (rule, json!({"repo": ["x", "acme-private"]}), true),
        (rule, json!({"repo": ["x", 1]}), false),
        (rule, json!({"repo": {"name": "x"}}), true),
        (rule, json!({"repo": [{"name": "x"}]}), true),
        ("mcp__github__create_pull_request(draft : false)", json!({"draft": false}), true),
        ("mcp__github__delete_repo(repo:acme-private*)", json!({"repo": "acme-private"}), false),
        // Claude Code passes over these two. They say what they mean, so they hold.
        ("mcp__github(repo:acme*)", json!({"repo": "acme"}), true),
        ("mcp__github__*(repo:acme*)", json!({"repo": "other"}), false),
    ] {
        let rules = RuleSet::new().with(Denies, rule);
        assert!(rules.problems().is_empty(), "{rule}: {:?}", rules.problems());
        let access = Access::Mcp(tool.0.clone());
        let call = Call { tool: &tool.1, input: &input, access: &access, mode: Bypass };
        let got = world.engine(rules, false).decide(&call).action;
        assert_eq!(got == Deny, holds, "{rule} for {input}: {got:?}");
        let allowed = RuleSet::new().with(Allows, rule);
        assert!(allowed.rules().is_empty() && allowed.problems().len() == 1, "{rule}");
    }
}

/// "Agent (subagents)" and https://code.claude.com/docs/en/skills.md#restrict-claudes-skill-access: under any of its names.
#[test]
fn an_agent_and_a_skill_are_meant_by_each_of_their_names() {
    let world = World::new();
    let agent =
        |rule: &str, input: Value| with(&world, &RuleSet::new().with(Denies, rule), "Task", &input, Bypass);
    for rule in ["Agent(general-purpose)", "Agent(general)", "Task(general)"] {
        for input in
            [json!({"subagent_type": "general"}), json!({"subagent_type": "general-purpose"}), json!({})]
        {
            assert_eq!(agent(rule, input.clone()), Deny, "{rule} for {input}");
        }
        assert_eq!(agent(rule, json!({"subagent_type": "explore"})), Allow, "{rule}");
    }
    assert_eq!(agent("Agent(Explore)", json!({})), Allow);

    let names = vec!["team-dep".to_owned(), "shown-name".to_owned()];
    let known = names.iter().map(|name| (name.clone(), names.clone())).collect();
    for rule in ["Skill(team-dep)", "Skill(shown-name)", "Skill(skill:shown-name)", "Skill(team-*)"] {
        let rules = RuleSet::new().with(Denies, rule);
        let engine = world.engine(rules, true).with_names_of_skills(Clone::clone(&known));
        for (name, expected) in [("team-dep", Deny), ("Shown-Name", Deny), ("other", Allow)] {
            let input = json!({"skill": name});
            let call = Call { tool: "Skill", input: &input, access: &Access::None, mode: Bypass };
            assert_eq!(engine.decide(&call).action, expected, "{rule} for {name}");
        }
    }
}

/// https://code.claude.com/docs/en/mcp.md#require-approval-for-a-specific-tool
#[test]
fn a_tool_that_needs_a_person_always_asks() {
    let world = World::new();
    let OfServer(name, called) = plain("bank", "grant_access");
    let tool = OfServer(McpName { needs_person: true, ..name }, called);
    for rules in [
        RuleSet::new(),
        RuleSet::new().with(Allows, "mcp__bank"),
        RuleSet::new().with(Allows, "mcp__bank__grant_access"),
    ] {
        for mode in [Default, PermissionMode::AcceptEdits, PermissionMode::Auto, Bypass] {
            let got = asked(&world, &rules, &tool, mode);
            assert_eq!((got.action, got.answered_by, got.offer), (Ask, AnsweredBy::Person, None), "{mode:?}");
        }
    }
    let refused = RuleSet::new().with(Denies, "mcp__bank");
    assert_eq!(asked(&world, &refused, &tool, Bypass).action, Deny);
}

/// "WebFetch": where a star stands, and a name that is written in another way.
#[test]
fn rules_for_pages() {
    let world = World::new();
    for (rule, host, holds) in [
        ("WebFetch(domain:example.com)", "example.com", true),
        ("WebFetch(domain:example.com)", "api.example.com", false),
        ("WebFetch(domain:*.example.com)", "a.b.example.com", true),
        ("WebFetch(domain:*.example.com)", "example.com", false),
        ("WebFetch(domain:*)", "example.org", true),
        ("WebFetch(domain:example.com.)", "example.com", true),
        ("WebFetch(domain:example.com)", "example.com.", true),
        ("WebFetch(domain:EXAMPLE.com)", "Example.COM", true),
        ("WebFetch(domain:exämple.com)", "xn--exmple-cua.com", true),
        // Each of these counts as the rule that was meant, and that is said.
        ("WebFetch(domain:example.com:8080)", "example.com", true),
        ("WebFetch(domain=example.com)", "example.com", true),
        ("WebFetch(domain:.example.com)", "api.example.com", true),
        ("WebFetch(url:https://example.com/*)", "example.com", true),
    ] {
        let rules = RuleSet::new().with(Denies, rule);
        assert!(!rules.careful() && rules.rules().len() == 1, "{rule}: {:?}", rules.problems());
        let access = Access::Network { url: format!("https://{host}/page") };
        let call = Call { tool: "WebFetch", input: &Value::Null, access: &access, mode: Bypass };
        assert_eq!(world.engine(rules, false).decide(&call).action == Deny, holds, "{rule} for {host}");
    }
}

/// A path that is written a little wrong still refuses what was meant, and the start says so.
#[test]
fn a_refusal_for_a_path_that_is_written_a_little_wrong_holds() {
    let world = World::new();
    let (secret, other) = (world.root.join(".env"), world.root.join("src/lib.rs"));
    for (rule, path, is_told) in [
        ("Read('./.env')", &secret, true),
        ("Read(\"./.env\")", &secret, true),
        ("Read(path:./.env)", &secret, true),
        ("Read(./.env)x", &secret, true),
        ("Read(./.env, ./src/lib.rs)", &secret, true),
        ("Read(./.env, ./src/lib.rs)", &other, true),
        ("Read(${HOME}/notes.txt)", &world.home.join("notes.txt"), true),
        ("Read(../out/**)", &world.out.join("secret.txt"), false),
        ("Read(./src/../.env)", &secret, false),
        ("Read(src/./lib.rs)", &other, false),
    ] {
        let rules = RuleSet::new().with(Denies, rule);
        assert_eq!(!rules.problems().is_empty(), is_told, "{rule}: {:?}", rules.problems());
        assert!(!rules.careful(), "{rule} asks about nothing else");
        let access = Access::Read { paths: vec![path.clone()] };
        let call = Call { tool: "Read", input: &Value::Null, access: &access, mode: Bypass };
        assert_eq!(world.engine(rules, false).decide(&call).action, Deny, "{rule}");
    }
}

/// A refusal with `..` holds for what it leads to. A permission never leaves the folder that it begins in.
#[test]
fn a_permission_does_not_climb_out_of_its_folder() {
    let world = World::new();
    for rule in ["Edit(../out/**)", "Edit(..)", "Edit(src/../../out/**)", "Edit(/../out/**)"] {
        let rules = RuleSet::new().with(Allows, rule);
        assert!(rules.rules().is_empty() && rules.problems()[0].message.contains("allows nothing"), "{rule}");
        let access = Access::Write { paths: vec![world.out.join("new.txt")] };
        let call = Call { tool: "Write", input: &Value::Null, access: &access, mode: Default };
        assert_eq!(world.engine(rules, false).decide(&call).action, Ask, "{rule}");
        let refused = world.engine(RuleSet::new().with(Denies, rule), false).decide(&call).action;
        assert_eq!(refused, Deny, "{rule}");
    }
}

/// "A tool matched by a bare-name glob deny rule is removed from Claude's context, the same as a bare tool name."
#[test]
fn what_is_refused_as_a_whole_needs_no_place_in_the_list() {
    let server = plain("gh", "read");
    for (rule, gone) in [
        ("*", "Bash Read Edit Task Skill WebFetch mcp"),
        ("mcp__*", "mcp"),
        ("mcp__gh", "mcp"),
        ("mcp__gh__*", "mcp"),
        ("W*", "WebFetch"),
        ("Bash", "Bash"),
        ("Bash(*)", "Bash"),
        ("Bash(rm *)", ""),
        ("Agent(*)", "Task"),
        ("Agent(Explore)", ""),
        ("Skill(*)", "Skill"),
        ("Read", "Read"),
        ("Read(./x)", ""),
        ("Edit", "Edit"),
        ("WebFetch(domain:*)", ""),
    ] {
        let rules = RuleSet::new().with(Denies, rule);
        let tools = ["Bash", "Read", "Edit", "Task", "Skill", "WebFetch"];
        let mut all: Vec<&str> = tools.into_iter().filter(|tool| rules.refuses_all_of(tool, None)).collect();
        all.extend(rules.refuses_all_of(&server.1, Some(&server.0)).then_some("mcp"));
        assert_eq!(all.join(" "), gone, "{rule}");
        assert!(!RuleSet::new().with(Asks, rule).refuses_all_of("Bash", None));
    }
    let but_one = RuleSet::new().with(Denies, "Read").with(Denies, "Read(!docs/**)");
    assert!(!but_one.refuses_all_of("Read", None), "one folder is left");
}

/// A patch makes files and changes them. `Write` is about making one, whatever the tool is called for this model.
#[test]
fn a_patch_makes_files_like_write_and_changes_them_like_edit() {
    let world = World::new();
    let patch = |behavior: Behavior, rule: &str, files: &[&str]| {
        let paths = files.iter().map(|file| world.root.join(file)).collect();
        let access = Access::Write { paths };
        let call = Call { tool: "apply_patch", input: &Value::Null, access: &access, mode: Bypass };
        world.engine(RuleSet::new().with(behavior, rule), false).decide(&call).action
    };
    for (behavior, expected) in [(Denies, Deny), (Asks, Ask)] {
        assert_eq!(patch(behavior, "Write", &["new.rs"]), expected);
        assert_eq!(patch(behavior, "Write", &["src/lib.rs", "new.rs"]), expected);
        assert_eq!(patch(behavior, "Write", &["src/lib.rs"]), Allow);
        assert_eq!(patch(behavior, "W*", &["new.rs"]), expected);
        assert_eq!(patch(behavior, "*", &["src/lib.rs"]), expected);
        assert_eq!(patch(behavior, "Edit", &["src/lib.rs"]), expected);
        assert_eq!(patch(behavior, "Edit", &["new.rs"]), expected);
    }
}

/// A rule can be for a server that only another project has. One letter beside a server of this one is a slip.
#[test]
fn a_rule_for_a_server_with_almost_that_name_is_said() {
    let servers = [McpName::new("github", ""), McpName::new("reports__v2", "")];
    for (rule, meant) in [
        ("mcp__githb__delete", Some("mcp__github__delete")),
        ("mcp__gihtub", Some("mcp__github")),
        ("mcp__GitHub__*", None),
        ("mcp__github__delet", None),
        ("mcp__reports", None),
        ("mcp__reports__v2__*", None),
        ("mcp__*__delete", None),
        ("mcp__linear__delete", None),
    ] {
        let rules = RuleSet::new().with(Denies, rule).with(Allows, rule);
        let found: Vec<String> =
            rules.for_misspelled_servers(&servers).into_iter().map(|(_, meant)| meant).collect();
        assert_eq!(found, Vec::from_iter(meant.map(str::to_owned)), "{rule}");
    }
}
