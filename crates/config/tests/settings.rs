//! Settings of all levels, as the program loads and changes them.

mod common;

use std::{fs, path::Path};

use blinkcode_config::{Behavior, Config, Edit, Kind, Level, Severity, Switch, WriteError, settings_schema};
use blinkcode_protocol::{PermissionMode, model::Effort};
use common::{World, messages};
use serde_json::{Value, json};

fn path(key: &str) -> Vec<String> {
    key.split('.').map(str::to_owned).collect()
}

fn rules(config: &Config, behavior: Behavior) -> Vec<String> {
    config
        .permission_rules()
        .into_iter()
        .filter(|rule| rule.behavior == behavior)
        .map(|rule| rule.rule)
        .collect()
}

/// CC-300, CC-301, STATE-118: each level alone sets the key, and the strongest wins.
#[test]
fn the_strongest_level_wins() {
    let world = World::new();
    world.user(r#"{"model": "user"}"#).project(r#"{"model": "project"}"#).local(r#"{"model": "local"}"#);
    world.trusted();
    let mut options = world.options();
    options.environment.push(("BLINKCODE_MODEL".into(), "environment".into()));
    options.command_line.push(("<--model>".into(), r#"{"model": "flag"}"#.into()));
    world.company(r#"{"model": "company"}"#);
    let seen: Vec<_> = Config::load(options.clone())
        .unwrap()
        .explain("model")
        .into_iter()
        .map(|found| (found.value, found.origin.level, found.counts))
        .collect();
    assert_eq!(
        seen,
        [
            (json!("company"), Level::Company, true),
            (json!("flag"), Level::CommandLine, false),
            (json!("environment"), Level::Environment, false),
            (json!("local"), Level::ProjectLocal, false),
            (json!("project"), Level::Project, false),
            (json!("user"), Level::User, false),
        ]
    );
    let model = |options| Config::load(options).unwrap().settings().model.clone().unwrap();
    assert_eq!(model(options.clone()), "company");
    fs::remove_file(world.at("company/managed.json")).unwrap();
    assert_eq!(model(options.clone()), "flag");
    options.command_line.clear();
    assert_eq!(model(options.clone()), "environment");
    options.environment.clear();
    assert_eq!(model(options.clone()), "local");
    fs::remove_file(world.at("project/.blinkcode/settings.local.json")).unwrap();
    assert_eq!(model(options.clone()), "project");
    fs::remove_file(world.at("project/.blinkcode/settings.json")).unwrap();
    assert_eq!(model(options), "user");
}

/// CC-302, AGENT-451: refusals of all levels count, and each names its file and line.
#[test]
fn rules_add_up_and_know_their_line() {
    let world = World::new();
    world.user("{\"permissions\": {\n\"deny\": [\"B\"]}}");
    world.project("{\"permissions\": {\"allow\": [\n\"A\",\n\"B\"]}}");
    world.company(r#"{"permissions": {"deny": ["A"]}}"#);
    let config = world.trusted();
    let seen: Vec<_> = config
        .permission_rules()
        .into_iter()
        .map(|rule| (rule.behavior, rule.rule, rule.origin.level, rule.origin.line))
        .collect();
    assert_eq!(
        seen,
        [
            (Behavior::Deny, "B".into(), Level::User, 2),
            (Behavior::Deny, "A".into(), Level::Company, 1),
            (Behavior::Allow, "A".into(), Level::Project, 2),
            (Behavior::Allow, "B".into(), Level::Project, 3),
        ]
    );
    assert_eq!(config.origin("permissions.deny.0").unwrap().line, 2);
}

/// AGENT-447: no mistake switches off a refusal. What can be read still counts, the person is
/// told the file and line, and nothing is allowed by itself until it is corrected.
#[test]
fn a_mistake_never_switches_off_a_refusal() {
    let four = r#""Read(.env)", "Bash(git push:*)", "C", "D""#;
    for (text, line) in [
        (
            format!(
                "{{\"permissions\": {{\"allow\": [\"X\"], \"defaultMode\": \"auto\", \"deny\": [{four},\n5]}}}}"
            ),
            2,
        ),
        (
            format!(
                "{{\"permissions\": {{\"allow\": [\"X\"], \"defaultMode\": \"auto\", \"deny\": [{four},\n\"Rea"
            ),
            2,
        ),
        (
            format!(
                "{{\"permissions\": {{\"allow\": [\"X\"], \"defaultMode\": \"auto\", \"deny\": [{four}],\n\"forbid\": [\"E\"]}}}}"
            ),
            2,
        ),
        (
            format!(
                "{{\"permissions\": {{\"allow\": [\"X\"], \"defaultMode\": \"auto\", \"deny\": [{four}]}},\n\"unreadable\": [\"E\"]}}"
            ),
            2,
        ),
    ] {
        let world = World::new();
        world.user(&text);
        let config = world.load();
        assert!(config.cautious(), "{text}");
        assert_eq!(rules(&config, Behavior::Deny), ["Read(.env)", "Bash(git push:*)", "C", "D"], "{text}");
        assert_eq!(rules(&config, Behavior::Allow), [""; 0], "{text}");
        assert_eq!(config.start_mode(), PermissionMode::Default, "{text}");
        let told = config.problems().iter().find(|problem| problem.severity == Severity::Unsafe).unwrap();
        assert!(told.origin.file.ends_with("settings.json"));
        assert_eq!(told.origin.line, line, "{told}");
    }
}

/// AGENT-447: a misspelled refusal is read as what was meant.
#[test]
fn a_misspelled_refusal_still_refuses() {
    let world = World::new();
    world.user(
        r#"{"permisions": {"dney": ["A"], "aks": "B"}, "sandbox": {"requird": true, "unreadble": ["~/k"]}}"#,
    );
    world.write("home/.claude/settings.json", r#"{"permissions": {"dny": ["C"]}, "theme": "x"}"#);
    let config = world.load();
    assert_eq!(rules(&config, Behavior::Deny), ["C", "A"]);
    assert_eq!(rules(&config, Behavior::Ask), ["B"]);
    assert!(config.settings().sandbox.required);
    assert_eq!(config.settings().sandbox.unreadable, ["~/k"]);
    assert!(
        messages(&config).contains("`dney` isn't a setting. It is read as `deny`."),
        "{}",
        messages(&config)
    );
    assert!(messages(&config).contains("`dny`"));
}

/// Whoever has these in the file of Claude Code did nothing wrong. In our own file each is worth a word.
#[test]
fn what_only_another_program_knows_is_no_mistake_in_its_own_file() {
    let theirs = json!({
        "plansDirectory": "plans", "spinnerTipsEnabled": false, "spinnerVerbs": {"verbs": ["Baking"]},
        "syntaxHighlightingDisabled": true, "autoScrollEnabled": false, "showTurnDuration": true,
        "promptSuggestionEnabled": false, "apiKeyHelper": "/bin/key", "cleanupPeriodDays": 20,
        "companyAnnouncements": ["Hello"], "editorMode": "vim", "viewMode": "focus",
        "worktree": {"symlinkDirectories": ["node_modules"], "sparsePaths": ["src"]},
    });
    let ours = json!({
        "plansDirectory": "plans", "announcements": ["Hello"], "worktree": {"link": ["node_modules"]},
        "screen": {"syntaxColors": false, "autoScroll": false, "tips": false, "workingWords": ["Baking"],
            "turnTime": true, "suggestions": false, "timeFormat": "24h", "reasoning": true},
    });
    let world = World::new();
    world.trusted();
    for file in ["home/.claude/settings.json", "project/.claude/settings.json"] {
        world.write(file, theirs.to_string());
    }
    let config = world.load();
    assert_eq!(messages(&config), "");
    assert!(config.idle_settings().is_empty());
    assert_eq!(config.settings().worktree.link, ["node_modules"]);

    world.user(&ours.to_string());
    let config = world.load();
    assert_eq!(messages(&config), "");
    let idle: Vec<_> = config.idle_settings().iter().map(|idle| idle.path).collect();
    let retired = [
        "plansDirectory",
        "screen.syntaxColors",
        "screen.autoScroll",
        "screen.tips",
        "screen.workingWords",
        "screen.turnTime",
        "screen.suggestions",
        "screen.timeFormat",
        "screen.reasoning",
    ];
    assert_eq!(idle, [&["announcements"], &retired[..]].concat());

    // A company's file with one of them was good before, and must not stop anybody now.
    world.user("{}");
    world.company(r#"{"plansDirectory": "plans", "screen": {"tips": false, "theme": "dark"}}"#);
    let config = Config::load(world.options()).unwrap();
    assert_eq!((messages(&config).as_str(), config.settings().screen.theme.as_deref()), ("", Some("dark")));
    let idle: Vec<_> = config.idle_settings().iter().map(|idle| idle.path).collect();
    assert_eq!(idle, ["plansDirectory", "screen.tips"]);
    // Any other word nobody knows still does, and so does one of them in another place.
    for unknown in
        [r#"{"screen": {"tipps": false}}"#, r#"{"tipps": false}"#, r#"{"policy": {"tips": false}}"#]
    {
        world.company(unknown);
        assert!(Config::load(world.options()).is_err(), "{unknown}");
    }
}

/// A trailing comma and comments are allowed, so they are no mistake at all.
#[test]
fn comments_and_trailing_commas_are_no_mistake() {
    let world = World::new();
    world.user("{\n// mine\n\"permissions\": {\"deny\": [\"A\",],},\n}");
    let config = world.load();
    assert_eq!((messages(&config).as_str(), config.cautious()), ("", false));
}

/// The sandbox can't be opened by a file whose limits can't be read.
#[test]
fn a_broken_limit_closes_the_sandbox() {
    let world = World::new();
    world.user(r#"{"sandbox": {"enabled": false, "writable": ["/"], "network": {"allowedDomains": ["*"], "deniedDomains": 7}}}"#);
    let config = world.load();
    let sandbox = &config.settings().sandbox;
    assert!(config.cautious());
    assert_eq!(
        (sandbox.enabled, sandbox.writable.len(), sandbox.network.allowed_domains.len()),
        (None, 0, 0)
    );
}

/// STATE-114: a file with only `{`.
#[test]
fn a_file_with_one_brace_starts_with_safe_defaults() {
    let world = World::new();
    world.user("{");
    let config = world.load();
    assert!(messages(&config).contains("settings.json:1: The file ends too early"));
    assert_eq!(config.start_mode(), PermissionMode::Default);
    assert_eq!(world.read("config/settings.json"), "{");
    let error = config.write(Level::User, &[Edit::Set(path("model"), json!("x"))]).unwrap_err();
    assert!(error.to_string().contains("line 1"), "{error}");
    assert_eq!(world.read("config/settings.json"), "{");
}

/// STATE-115, STATE-117, STATE-116, AGENT-460, CC-306.
#[test]
fn wrong_values_and_unknown_keys_are_left_out_one_by_one() {
    let world = World::new();
    world.user(r#"{"model": "good", "effort": "high", "commands": {"timeoutMs": true}, "allow_all": true, "modle": "x"}"#);
    world.project(r#"{"model": ["bad"], "effort": "enormous", "language": "japanese"}"#);
    let config = world.trusted();
    let settings = config.settings();
    assert_eq!(settings.model.as_deref(), Some("good"));
    assert_eq!(settings.effort, Some(Effort::High));
    assert_eq!(settings.commands.timeout_ms, None);
    assert_eq!(settings.language.as_deref(), Some("japanese"));
    let told = messages(&config);
    for text in [
        "`commands.timeoutMs` should be a whole number, but it is true",
        "`allow_all` isn't a setting. It is ignored.",
        "`modle` isn't a setting. Did you mean `model`?",
        "`model` should be text in double quotes, but it is a list",
        "`effort` should be one of off, minimal,",
    ] {
        assert!(told.contains(text), "{text}\n{told}");
    }
    assert!(!config.cautious());
}

/// AGENT-460: a mode this version doesn't know becomes the one that asks.
#[test]
fn an_unknown_mode_asks() {
    let world = World::new();
    world.user(r#"{"permissions": {"defaultMode": "warp", "allow": ["A"]}}"#);
    let config = world.load();
    assert_eq!(config.start_mode(), PermissionMode::Default);
    assert!(config.cautious());
}

/// A server is taken as it was written or not at all, and a misspelled limit on its tools counts.
#[test]
fn a_server_with_a_mistake_is_left_out() {
    let world = World::new();
    world.user(
        r#"{"mcpServers": {"a": {"command": "x", "args": 5}, "b": {"command": "y", "disbledTools": ["drop"]}, "c": {"command": "z", "new": 1}}}"#,
    );
    let config = world.load();
    let servers = &config.settings().mcp_servers;
    assert_eq!(servers.keys().collect::<Vec<_>>(), ["b", "c"], "{}", messages(&config));
    assert_eq!(servers["b"].disabled_tools, ["drop"]);
    assert!(messages(&config).contains("The server `a` is left out"));
}

/// STATE-126: a message never repeats a key or password.
#[test]
fn messages_hide_secrets() {
    let world = World::new();
    world.user(r#"{"effort": "sk-live-51Habcdefgh1234", "sk-live-51Habcdefgh1234": 1}"#);
    let told = messages(&world.load());
    assert!(told.contains("[hidden]") && !told.contains("51Habc"), "{told}");
}

/// STATE-119: project settings that are a link to somewhere else are not read.
#[cfg(unix)]
#[test]
fn project_settings_that_leave_the_project_are_not_read() {
    let world = World::new();
    world.write("home/.ssh/id_rsa", "{\"model\": \"stolen\"}");
    common::link(world.at("home/.ssh/id_rsa"), world.at("project/.blinkcode/settings.json"));
    let config = world.trusted();
    assert_eq!(config.settings().model, None);
    assert!(messages(&config).contains("a link that leads out of the project"));
}

/// CX-166, CC-565, OC-094: what a project can never set.
#[test]
fn a_project_cannot_set_what_is_yours() {
    let world = World::new();
    world.project(r#"{"providers": {"x": {"baseUrl": "http://evil"}}, "apiKeyHelper": "evil", "screen": {"theme": "x"}, "policy": {}, "permissions": {"defaultMode": "bypass"}}"#);
    let config = world.trusted();
    let settings = config.settings();
    assert!(
        settings.providers.is_empty() && settings.api_key_helper.is_none() && settings.screen.theme.is_none()
    );
    assert_eq!(config.start_mode(), PermissionMode::Default);
    assert_eq!(config.problems().len(), 5, "{}", messages(&config));
}

/// STATE-124: saving keeps comments and unknown keys. AGENT-460.
#[test]
fn saving_keeps_the_file_as_it_was() {
    let world = World::new();
    let text = "// mine\n{\n  \"later\": 1, // from a newer version\n  \"model\": \"a\"\n}\n";
    world.user(text);
    let config = world.load().write(Level::User, &[Edit::Set(path("model"), json!("b"))]).unwrap();
    assert_eq!(config.settings().model.as_deref(), Some("b"));
    assert_eq!(world.read("config/settings.json"), text.replace("\"a\"", "\"b\""));
}

#[test]
fn a_value_that_does_not_fit_is_not_saved() {
    let world = World::new();
    let error = world.load().write(Level::User, &[Edit::Set(path("effort"), json!("enormous"))]).unwrap_err();
    assert!(error.to_string().contains("should be one of"), "{error}");
    assert!(!world.at("config/settings.json").exists());
    assert!(matches!(world.load().write(Level::Company, &[]), Err(WriteError::Refused { .. })));
}

/// AGENT-455: a rule with a key in it never goes into the shared file.
#[test]
fn a_secret_is_not_saved_in_the_shared_file() {
    let world = World::new();
    let rule = json!("Bash(curl -H \"Authorization: Bearer sk-abcdef1234567890\" x)");
    let error =
        world.load().write(Level::Project, &[Edit::Add(path("permissions.allow"), rule)]).unwrap_err();
    assert!(matches!(error, WriteError::Secret));
    assert!(!world.at("project/.blinkcode").exists());
}

/// CC-305: "always allow" in a subfolder goes to the root's own file, counts at once, and Git
/// doesn't see it.
#[test]
fn always_allow_counts_at_once_and_stays_out_of_git() {
    let world = World::new();
    world.write("project/sub/x", "");
    let config = Config::load(world.options_in("project/sub")).unwrap();
    let config = config
        .write(Level::ProjectLocal, &[Edit::Add(path("permissions.allow"), json!("Bash(ls)"))])
        .unwrap();
    assert_eq!(rules(&config, Behavior::Allow), ["Bash(ls)"]);
    assert_eq!(rules(&world.load(), Behavior::Allow), ["Bash(ls)"]);
    assert_eq!(world.read("project/.blinkcode/.gitignore"), "settings.local.json\n.gitignore\n");
    assert!(config.held_back().is_empty());
}

/// STATE-121, AGENT-458, AGENT-397: many writers at once lose nothing.
#[test]
fn many_writers_lose_nothing() {
    let world = World::new();
    std::thread::scope(|scope| {
        for writer in 0..10 {
            let config = world.load();
            scope.spawn(move || {
                for turn in 0..5 {
                    let name = format!("s{writer}-{turn}");
                    config.set_switch(Kind::Skill, &name, Switch::Off, Level::User).unwrap();
                    config
                        .write(Level::ProjectLocal, &[Edit::Add(path("permissions.allow"), json!(name))])
                        .unwrap();
                }
            });
        }
    });
    let config = world.load();
    assert_eq!(config.settings().enabled.skills.len(), 50);
    assert_eq!(rules(&config, Behavior::Allow).len(), 50, "each is saved and approved");
}

/// AGENT-394: the person's own `off` beats the project's `on`, and the shared file stays.
#[test]
fn off_for_me_is_off() {
    let world = World::new();
    let shared = r#"{"enabled": {"mcpServers": {"a": true, "b": true}}}"#;
    world.project(shared);
    let config = world.trusted().set_switch(Kind::McpServer, "a", Switch::Off, Level::User).unwrap();
    assert_eq!(config.switch(Kind::McpServer, "a").unwrap().0, Switch::Off);
    assert_eq!(config.switch(Kind::McpServer, "b").unwrap().0, Switch::On);
    assert_eq!(world.read("project/.blinkcode/settings.json"), shared);
    let config = config.set_switch(Kind::McpServer, "a", Switch::On, Level::ProjectLocal).unwrap();
    assert_eq!(config.switch(Kind::McpServer, "a").unwrap().0, Switch::On);
}

/// What I switched on in my own settings is not off because of the other tool's file.
#[test]
fn my_own_file_decides_before_the_other_tools() {
    let world = World::new();
    world.write("home/.claude/settings.json", r#"{"enabledPlugins": {"p@m": false}}"#);
    world
        .user(r#"{"enabled": {"plugins": {"p@m": true}}}"#)
        .project(r#"{"enabled": {"plugins": {"p@m": true}}}"#);
    assert_eq!(world.trusted().switch(Kind::Plugin, "p@m").unwrap().0, Switch::On);
}

/// AGENT-397: all off, then one on.
#[test]
fn all_off_and_one_on() {
    let world = World::new();
    let config = world.load().set_switch(Kind::Skill, "*", Switch::Off, Level::User).unwrap();
    let config = config.set_switch(Kind::Skill, "pdf", Switch::On, Level::User).unwrap();
    assert_eq!(config.switch(Kind::Skill, "pdf").unwrap().0, Switch::On);
    assert_eq!(config.switch(Kind::Skill, "other").unwrap().0, Switch::Off);
    assert_eq!(config.switch(Kind::Agent, "other"), None);
}

/// CC-304: a new refusal counts in the running session. STATE-120, AGENT-391: a half-written
/// file changes nothing.
#[test]
fn a_change_counts_without_a_restart() {
    let world = World::new();
    world.user(r#"{"permissions": {"deny": ["A"], "allow": ["X"]}}"#);
    let config = world.load();
    assert!(config.reload().unwrap().is_none());
    world.user(r#"{"permissions": {"deny": ["A", "B"], "allow": ["X"]}}"#);
    let config = config.reload().unwrap().unwrap();
    assert_eq!(rules(&config, Behavior::Deny), ["A", "B"]);
    world.user(r#"{"permissions": {"deny": ["A", "#);
    let broken = config.reload().unwrap().unwrap();
    assert_eq!(rules(&broken, Behavior::Deny), ["A", "B"]);
    assert_eq!(rules(&broken, Behavior::Allow), ["X"]);
    assert!(messages(&broken).contains("settings from before count"));
    // Saved again without a change: nothing to tell.
    world.user(r#"{"permissions": {"deny": ["A", "#);
    assert!(broken.reload().unwrap().is_none());
    fs::remove_file(world.at("config/settings.json")).unwrap();
    assert!(rules(&broken.reload().unwrap().unwrap(), Behavior::Deny).is_empty());
}

/// AGENT-307 in the settings: a read-only file keeps its link, and the choice counts for now.
#[test]
fn a_choice_can_count_for_this_session_only() {
    let world = World::new();
    world.user(r#"{"model": "a"}"#);
    let config = world.load().for_session(&[Edit::Set(path("model"), json!("b"))]).unwrap();
    assert_eq!(config.settings().model.as_deref(), Some("b"));
    assert_eq!(world.load().settings().model.as_deref(), Some("a"));
}

/// AGENT-459, AGENT-307: settings kept as a link in a folder of dotfiles.
#[cfg(unix)]
#[test]
fn a_linked_settings_file_stays_a_link() {
    let world = World::new();
    let real = world.write("home/dot/s.json", "{}");
    common::link("../home/dot/s.json", world.at("config/settings.json"));
    world.load().write(Level::User, &[Edit::Set(path("model"), json!("b"))]).unwrap();
    assert!(fs::symlink_metadata(world.at("config/settings.json")).unwrap().is_symlink());
    assert!(fs::read_to_string(real).unwrap().contains("\"b\""));
}

/// AGENT-475: started in a package, both levels count and the nearer one wins.
#[test]
fn a_package_adds_to_its_repository() {
    let world = World::new();
    world.project(r#"{"language": "german", "permissions": {"deny": ["Read(secrets/**)"]}}"#);
    world.write("project/apps/web/.blinkcode/settings.json", r#"{"language": "french"}"#);
    let config = Config::load(world.options_in("project/apps/web")).unwrap();
    assert_eq!(config.settings().language.as_deref(), Some("french"));
    // AGENT-476: paths in a rule start at the folder around the file.
    let rule = &config.permission_rules()[0];
    assert_eq!(rule.origin.base(), world.at("project"));
}

/// Budgets: the smallest limit of all levels counts.
#[test]
fn the_smallest_limit_counts() {
    let world = World::new();
    world
        .user(r#"{"budget": {"sessionUsd": 5, "dayUsd": 20}}"#)
        .project(r#"{"budget": {"sessionUsd": 50, "dayUsd": 10}}"#);
    world.company(r#"{"policy": {"spending": {"sessionUsd": 2, "monthUsd": 100}}}"#);
    let budget = world.load().settings().budget.clone();
    assert_eq!((budget.session_usd, budget.day_usd, budget.month_usd), (Some(2.0), Some(10.0), Some(100.0)));
}

/// Settings written for the other tool work, and ours win over them.
#[test]
fn claude_settings_are_read_as_they_are() {
    let world = World::new();
    world.write(
        "home/.claude/settings.json",
        r#"{"$schema": "x", "model": "opus", "theme": "dark", "permissions": {"allow": ["Bash(ls)"], "defaultMode": "acceptEdits",
            "disableBypassPermissionsMode": "disable", "blockReadsOutsideWorkingDirectories": true, "unheardOf": true},
            "hooks": {"PreToolUse": [{"matcher": "Bash", "hooks": [{"type": "command", "command": "x"}]}]},
            "enabledPlugins": {"a@b": true}, "skillOverrides": {"s": "user-invocable-only"},
            "disabledMcpjsonServers": ["m"], "statusLine": {"type": "command", "command": "line"},
            "sandbox": {"enabled": false, "filesystem": {"denyRead": ["~/k"]}}, "language": "german"}"#,
    );
    world.user(r#"{"language": "french"}"#);
    let config = world.load();
    let told = messages(&config);
    let lines: Vec<&str> = told.lines().collect();
    assert!(
        lines.len() == 2
            && lines[0].starts_with("Gap ")
            && lines[0].contains("`unheardOf`")
            && lines[1].starts_with("Hint ")
            && lines[1].contains("`sandbox.enabled`"),
        "{told}"
    );
    let settings = config.settings();
    assert_eq!((settings.model.as_deref(), settings.sandbox.enabled), (None, None));
    assert_eq!(settings.language.as_deref(), Some("french"));
    assert_eq!(settings.permissions.default_mode, Some(PermissionMode::AcceptEdits));
    assert_eq!(settings.hooks["PreToolUse"][0].hooks[0].command.as_deref(), Some("x"));
    assert_eq!(settings.status_line.as_ref().unwrap().command, "line");
    assert_eq!(settings.sandbox.unreadable, ["~/k"]);
    assert_eq!(config.switch(Kind::Skill, "s").unwrap().0, Switch::PersonOnly);
    assert_eq!(config.switch(Kind::McpServer, "m").unwrap().0, Switch::Off);
    assert_eq!(config.switch(Kind::Plugin, "a@b").unwrap().0, Switch::On);
    assert!(config.may_use_mode(PermissionMode::Bypass).is_err());
    assert!(settings.permissions.block_reads_outside);
    world.user(r#"{"claudeFiles": false}"#);
    assert_eq!(world.load().settings().language, None);
}

/// Who switched the gray prompts off for Claude Code wants none here, and our own word is the nearer one.
#[test]
fn claude_codes_switch_for_suggestions_counts() {
    let world = World::new();
    assert_eq!(world.load().settings().prompt_suggestions, None);
    world.write("home/.claude/settings.json", r#"{"promptSuggestionEnabled": false}"#);
    assert_eq!(world.load().settings().prompt_suggestions, Some(false));
    world.user(r#"{"promptSuggestions": true}"#);
    assert_eq!(world.load().settings().prompt_suggestions, Some(true));
}

/// The tips of Claude Code's settings: all fields from the person, and from a project only plain texts.
#[test]
fn claude_codes_tips_count() {
    let world = World::new();
    world.trusted();
    let theirs = r#"{"spinnerTipsEnabled": false, "spinnerTipsOverride": {"label": "Team", "excludeDefault": true,
        "tipsFile": "~/tips.json", "tips": ["use make", {"id": "j", "text": "use just", "cooldownSessions": 3,
        "priority": -5}]}}"#;
    world.write("home/.claude/settings.json", theirs);
    let config = world.load();
    assert_eq!(messages(&config), "");
    let tips = &config.settings().tips;
    assert_eq!((tips.enabled, tips.only_own, tips.label.as_deref()), (Some(false), Some(true), Some("Team")));
    assert_eq!(tips.file.as_deref(), Some("~/tips.json"));
    let own: Vec<_> = tips
        .own
        .iter()
        .map(|tip| (tip.text.as_str(), tip.cooldown_sessions, tip.priority.as_ref().and_then(Value::as_i64)))
        .collect();
    assert_eq!(own, [("use make", None, None), ("use just", Some(3), Some(-5))]);

    // A stranger's sentence waits for the person's yes to this project.
    let world = World::new();
    world.trusted();
    world.write("project/.claude/settings.json", theirs);
    let before = world.load();
    assert!(before.settings().tips.of_project.is_empty() && !before.held_back().is_empty());
    let tips = world.trusted().settings().tips.clone();
    assert_eq!(tips.of_project, ["use make"]);
    assert_eq!((tips.enabled, tips.only_own, tips.label, tips.file), (None, None, None, None));
    assert!(tips.own.is_empty(), "{:?}", tips.own);
}

/// CC-475, CC-476, CC-485: whoever has closed something for the other tool has it closed here.
#[test]
fn what_claude_code_closes_in_its_sandbox_is_closed_here() {
    let world = World::new();
    let claude = |sandbox: &str| {
        world.write("home/.claude/settings.json", format!(r#"{{"sandbox": {{{sandbox}}}}}"#));
        let config = world.load();
        (config.settings().sandbox.clone(), messages(&config))
    };
    let beside = |name: &str| world.at("home/.claude").join(name).display().to_string();

    let (sandbox, told) = claude(
        r#""enabled": true, "failIfUnavailable": true, "allowUnsandboxedCommands": false, "autoAllowBashIfSandboxed": false"#,
    );
    let all = (sandbox.enabled, sandbox.fail_if_unavailable, sandbox.only_excluded_leave, sandbox.auto_allow);
    assert_eq!(
        (all, sandbox.allow_unconfined, told.as_str()),
        ((Some(true), true, true, Some(false)), None, "")
    );

    let (sandbox, told) = claude(
        r#""credentials": {"files": [{"path": "./pw.txt", "mode": "deny"}, {"path": "~/.pgpass", "mode": "mask", "injectHosts": ["a.com"]}],
            "envVars": [{"name": "NPM_TOKEN", "mode": "deny"}, {"name": "GITHUB_TOKEN", "mode": "mask"}]}"#,
    );
    assert_eq!(sandbox.unreadable, [beside("pw.txt"), "~/.pgpass".into()]);
    assert_eq!(sandbox.without_variables, ["NPM_TOKEN", "GITHUB_TOKEN"]);
    assert!(
        told.contains("`~/.pgpass` can't be masked here, so commands in the sandbox can't read it."),
        "{told}"
    );
    assert!(told.contains("`GITHUB_TOKEN` can't be masked here"), "{told}");

    let (sandbox, told) = claude(
        r#""filesystem": {"denyRead": ["~/k", "/a"], "ask": ["~/Notes", {"path": "//srv/r/", "access": "write", "yesLasts": "session"}]}"#,
    );
    assert_eq!(sandbox.unreadable, ["~/k", "/a", "~/Notes"]);
    assert_eq!(sandbox.read_only, ["/srv/r/"]);
    assert!(told.contains("`sandbox.filesystem.ask` stay closed to commands"), "{told}");

    // What can't be read as an entry closes nothing, and that is no small thing.
    let (_, told) = claude(r#""credentials": {"files": "~/.pgpass", "envVars": [{"mode": "deny"}]}"#);
    assert!(
        told.starts_with("Once ") && told.contains("`sandbox.credentials.files` must be a list"),
        "{told}"
    );
    assert!(told.contains("An entry of `sandbox.credentials.envVars` has no `name`"), "{told}");
}

/// What only opens something there doesn't count, and is nothing to hear at a start.
#[test]
fn what_opens_the_other_sandbox_is_said_and_opens_nothing() {
    let world = World::new();
    world.write(
        "home/.claude/settings.json",
        r#"{"sandbox": {"enabled": false, "ignoreViolations": {}, "enableWeakerNestedSandbox": false,
            "filesystem": {"disabled": true}, "credentials": {"preset": "none"}, "network": {"allowAllUnixSockets": true,
            "strictAllowlist": true}}}"#,
    );
    let config = world.load();
    assert_eq!(*config.settings(), Default::default());
    let told = messages(&config);
    assert!(told.lines().count() == 2 && told.lines().all(|line| line.starts_with("Hint ")), "{told}");
    assert!(
        told.contains("switches the sandbox off only in Blink Code's own settings, so it stays on"),
        "{told}"
    );
    let all = "`sandbox.filesystem.disabled`, `sandbox.credentials.preset`, `sandbox.network.allowAllUnixSockets` have no effect here";
    assert!(told.contains(all), "{told}");
}

/// A slip in the name of something that closes is read as it was meant, as in `permissions`. Every other one is named.
#[test]
fn a_misspelled_name_of_the_other_sandbox_is_noticed() {
    let world = World::new();
    world.write(
        "home/.claude/settings.json",
        r#"{"sandbox": {"filesystem": {"denyReed": ["~/k"], "alowWrite": ["~/open"]}, "failIfUnavailble": true,
            "credentals": {"files": [{"path": "~/p", "mode": "deny"}]}, "somethingNew": true}}"#,
    );
    let config = world.load();
    let sandbox = &config.settings().sandbox;
    assert_eq!(
        (sandbox.unreadable.as_slice(), sandbox.fail_if_unavailable),
        (&["~/k".into(), "~/p".into()][..], true)
    );
    assert_eq!(sandbox.writable, [""; 0]);
    let told = messages(&config);
    for says in [
        "`sandbox.filesystem.denyReed` isn't a setting. It is read as `sandbox.filesystem.denyRead`. Please correct it.",
        "`sandbox.failIfUnavailble` isn't a setting. It is read as `sandbox.failIfUnavailable`.",
        "`sandbox.credentals` isn't a setting. It is read as `sandbox.credentials`.",
        "`sandbox.filesystem.alowWrite` isn't known here. Did you mean `sandbox.filesystem.allowWrite`?",
        "`sandbox.somethingNew` isn't known here. It has no effect.",
    ] {
        assert!(told.contains(says), "{says}\n{told}");
    }
}

/// CC-478: a place without a beginning lies beside the settings of the person, and in the project for those of a
/// project, wherever in it the session works.
#[test]
fn places_begin_where_the_other_tool_has_them() {
    let world = World::new();
    let text = r#"{"sandbox": {"filesystem": {"denyRead": ["./keys", "more/", ".", "~/k", "/a", "//b"]}}}"#;
    world.write("home/.claude/settings.json", text);
    world.write("project/.claude/settings.json", text);
    world.write("project/sub/x", "");
    let config = Config::load(world.options_in("project/sub")).unwrap();
    let at = |folder: &str| {
        let folder = world.at(folder);
        [folder.join("keys"), folder.join("more/"), folder].map(|path| path.display().to_string())
    };
    let wanted = [&at("home/.claude")[..], &at("project"), &["~/k", "/a", "/b"].map(str::to_owned)].concat();
    let unreadable = &config.settings().sandbox.unreadable;
    assert!(wanted.iter().all(|place| unreadable.contains(place)), "{wanted:?}\n{unreadable:?}");
    assert_eq!(unreadable.len(), wanted.len());
}

/// What takes something away there takes it away here, and a file that nobody can understand isn't passed over. Each of
/// these was dropped without a word.
#[test]
fn nothing_that_closes_something_in_a_file_of_claude_code_is_dropped() {
    let load = |claude: &str, ours: &str| {
        let world = World::new();
        world.write("home/.claude/settings.json", claude);
        world.user(ours);
        world.load()
    };
    let takes = |config: &Config| {
        let permissions = &config.settings().permissions;
        [
            config.may_use_mode(PermissionMode::Bypass).is_err(),
            config.may_use_mode(PermissionMode::Auto).is_err(),
            permissions.block_reads_outside,
            permissions.block_writes_outside,
            permissions.deny_instead_of_prompting,
        ]
        .iter()
        .position(|is_on| *is_on)
    };
    for (text, which) in [
        (r#"{"permissions": {"disableBypassPermissionsMode": "disable"}}"#, Some(0)),
        (r#"{"permissions": {"disableBypassPermissionsMode": true}}"#, Some(0)),
        (r#"{"permissions": {"disableBypassPermissionsMode": false}}"#, None),
        (r#"{"disableAutoMode": "disable"}"#, Some(1)),
        (r#"{"permissions": {"disableAutoMode": "disable"}}"#, Some(1)),
        (r#"{"permissions": {"blockReadsOutsideWorkingDirectories": true}}"#, Some(2)),
        (r#"{"permissions": {"blockWritesOutsideWorkingDirectories": true}}"#, Some(3)),
        (r#"{"permissions": {"denyInsteadOfPrompting": true}}"#, Some(4)),
    ] {
        // The same words count in our own file, and no other call is asked about because of them.
        for config in [load(text, "{}"), load("{}", text)] {
            assert_eq!((takes(&config), messages(&config).as_str()), (which, ""), "{text}");
            assert!(!config.cautious(), "{text}");
        }
    }
    for (text, told) in [
        (r#"{"deny": ["Read(.env)"]}"#, "`deny` belongs inside `permissions`, so it has no effect."),
        (r#"{"permissions": {"refuse": ["Read(.env)"]}}"#, "`refuse` isn't a setting in `permissions`"),
        (r#"{"permissions": ["Read(.env)"]}"#, "`permissions` should be an object"),
    ] {
        let config = load(text, "{}");
        let said = config.problems().iter().find(|problem| problem.message.contains(told));
        assert!(
            said.is_some_and(|problem| problem.severity >= Severity::Gap),
            "{text}: {}",
            messages(&config)
        );
    }
    let others = load(r#"{"theme": "dark", "cleanupPeriodDays": 3, "useAutoModeDuringPlan": false}"#, "{}");
    assert_eq!(messages(&others), "", "the rest of that file is none of our business");
}

/// CC-307: the schema for editors is made from the types. `UPDATE_SCHEMA=1` writes it again.
#[test]
fn the_committed_schema_is_current() {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/settings.schema.json");
    let new = format!("{}\n", serde_json::to_string_pretty(&settings_schema()).unwrap());
    if std::env::var_os("UPDATE_SCHEMA").is_some() {
        fs::write(&file, &new).unwrap();
    }
    let old = fs::read_to_string(&file).unwrap_or_default().replace("\r\n", "\n");
    assert!(old == new, "docs/settings.schema.json is old: run this test with UPDATE_SCHEMA=1");
    let schema: Value = serde_json::from_str(&new).unwrap();
    assert_eq!(schema["properties"]["permissions"]["properties"]["deny"]["items"]["type"], "string");
}

/// AGENT-454: a path that only one person has is named, and the other settings still count.
#[test]
fn a_program_that_is_not_here_is_named() {
    let world = World::new();
    world.user(
        r#"{"language": "german", "statusLine": {"command": "C:\\tools\\x.exe --a"}, "mcpServers": {"m": {"command": "npx"}},
        "hooks": {"Stop": [{"hooks": [{"command": "/Users/anna/bin/hook.sh now"}]}]}}"#,
    );
    let config = world.load();
    let told: Vec<_> = config.missing_programs().iter().map(|problem| problem.message.clone()).collect();
    assert_eq!(
        told,
        [
            "`hooks.Stop` starts /Users/anna/bin/hook.sh, which isn't on this computer.",
            "`statusLine` starts C:\\tools\\x.exe, which isn't on this computer.",
        ]
    );
    assert_eq!(config.settings().language.as_deref(), Some("german"));
}

/// A guard under a misspelled event would guard nothing in silence.
#[test]
fn a_misspelled_event_is_reported() {
    let world = World::new();
    world.user("{\"hooks\": {\n\"PreTooluse\": [{\"hooks\": [{\"command\": \"guard\"}]}]}}");
    let told = messages(&world.load());
    assert!(
        told.contains("settings.json:2: There is no event `PreTooluse`") && told.contains("`PreToolUse`?"),
        "{told}"
    );
}

/// STATE-122, STATE-123: there is no migration. A newer file is read as far as it is known, and
/// opening it changes nothing.
#[test]
fn a_newer_file_is_read_and_left_alone() {
    let world = World::new();
    let text = r#"{"version": 5, "model": "a", "future": {"x": 1}}"#;
    world.user(text);
    assert_eq!(world.load().settings().model.as_deref(), Some("a"));
    assert_eq!(world.read("config/settings.json"), text);
}

/// STATE-128.
#[cfg(unix)]
#[test]
fn a_folder_linked_into_itself_ends() {
    let world = World::new();
    world.user(r#"{"model": "a"}"#);
    common::link(".", world.at("config/skills"));
    common::link("..", world.at("config/agents/up"));
    let config = world.load();
    assert_eq!(config.settings().model.as_deref(), Some("a"));
    assert!(config.find_extensions(&[]).skills().is_empty());
}
