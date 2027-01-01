//! What the company and the person decide about what may run.

mod common;

use blinkcode_config::{Behavior, Config, Edit, ExtraPolicy, Level};
use blinkcode_protocol::PermissionMode;
use common::{World, messages};
use serde_json::json;

/// AGENT-448, CC-936: a policy with any mistake in it stops the start and names the file.
#[test]
fn a_broken_policy_stops_the_start() {
    for text in [
        r#"{"permissions": {"deny": ["A"}}"#,
        r#"{"permissions": {"deny": 7}}"#,
        r#"{"policy": {"sandboxRequired": "yes"}}"#,
        r#"{"policy": {"sandboxReqired": true}}"#,
        r#"{"polcy": {"sandboxRequired": true}}"#,
        r#"{"sandboxRequired": true}"#,
        r#"{"policy": {"deniedModes": ["bypas"]}}"#,
        r#"{"policy": {"allowedMcpServers": [{"nmae": "x"}]}}"#,
        r#"{"policy": {"a": 1}, "policy": {}}"#,
        "[]",
    ] {
        let world = World::new();
        world.company(text);
        let error = world.try_load().expect_err(text);
        assert!(error.file.ends_with("managed.json"), "{error}");
        assert!(error.to_string().contains("ask your administrator"), "{error}");
    }
}

/// AGENT-448: a rule given as text, not as a list, is still the rule.
#[test]
fn one_refusal_without_a_list_counts() {
    let world = World::new();
    world.company(r#"{"permissions": {"deny": "Bash"}}"#);
    assert_eq!(world.load().permission_rules()[0].rule, "Bash");
}

#[cfg(unix)]
#[test]
fn a_policy_that_cannot_be_read_stops_the_start() {
    let world = World::new();
    std::fs::create_dir_all(world.at("company/managed.json")).unwrap();
    assert!(world.try_load().is_err());
}

/// AGENT-450: the company refuses `bypass`, and no way around it works.
#[test]
fn a_refused_mode_is_refused_everywhere() {
    let world = World::new();
    world.company(r#"{"policy": {"deniedModes": ["bypass"], "sandboxRequired": true}}"#);
    world.user(r#"{"permissions": {"defaultMode": "bypass"}, "sandbox": {"enabled": false, "allowUnconfined": true, "excludedCommands": ["x"]}}"#);
    let mut options = world.options();
    options.environment.push(("BLINKCODE_PERMISSION_MODE".into(), "bypass".into()));
    options.command_line.push((
        "<--mode>".into(),
        r#"{"permissions": {"defaultMode": "bypass"}, "sandbox": {"enabled": false}}"#.into(),
    ));
    let config = Config::load(options).unwrap();
    assert_eq!(config.start_mode(), PermissionMode::Default);
    assert!(config.may_use_mode(PermissionMode::Bypass).is_err());
    let sandbox = &config.settings().sandbox;
    assert_eq!(
        (sandbox.enabled, sandbox.required, sandbox.allow_unconfined),
        (Some(true), true, Some(false))
    );
    assert!(sandbox.excluded_commands.is_empty());
}

/// CC-488: what a person has closed no project opens, trusted or not. What a project closes counts at once, and the person's
/// own last word is that of the command line.
#[test]
fn a_project_closes_and_never_takes_back() {
    let keys = [("enabled", true), ("autoAllow", false), ("allowUnconfined", false)];
    let sandbox = |closed: bool| {
        let all: serde_json::Map<_, _> = keys
            .iter()
            .map(|(key, closes)| ((*key).to_owned(), json!(if closed { *closes } else { !closes })))
            .collect();
        json!({"sandbox": all, "memory": {"enabled": !closed}}).to_string()
    };
    let (closed, open) = (sandbox(true), sandbox(false));
    let now = |config: &Config| {
        let settings = config.settings();
        let (sandbox, memory) = (&settings.sandbox, settings.memory.enabled);
        [sandbox.enabled.map(|on| !on), sandbox.auto_allow, sandbox.allow_unconfined, memory]
    };
    for (person, project, on_the_line, wanted) in [
        (&closed, &open, None, [Some(false); 4]),
        (&open, &closed, None, [Some(false); 4]),
        (&closed, &open, Some(&open), [Some(true); 4]),
        (&open, &open, None, [Some(true); 4]),
    ] {
        let world = World::new();
        world.user(person).project(project);
        let mut options = world.options();
        options.command_line.extend(on_the_line.map(|text| ("<--settings>".into(), text.clone())));
        let config = Config::load(options).unwrap();
        let trusted = config.trust_project(false).unwrap();
        assert_eq!(now(&trusted), wanted, "{person} {project}");
        // What closes waits for no yes, and has nothing to ask.
        assert_eq!(now(&config), wanted, "{person} {project}");
    }
}

/// The file of one person in a project is theirs while Git doesn't have it. Everywhere else anybody can have brought it.
#[test]
fn my_own_file_in_a_project_opens_what_i_have_closed() {
    let world = World::new();
    world.user(r#"{"sandbox": {"autoAllow": false}}"#);
    let file = world.write("project/.blinkcode/settings.local.json", r#"{"sandbox": {"autoAllow": true}}"#);
    let now = || world.load().trust_project(false).unwrap().settings().sandbox.auto_allow;
    assert_eq!(now(), Some(false), "without a repository");
    let git = |args: &[&str]| {
        let mut git = std::process::Command::new("git");
        assert!(git.args(args).current_dir(world.at("project")).status().unwrap().success());
    };
    git(&["init", "-q"]);
    assert_eq!(now(), Some(true));
    git(&["add", "-f", file.to_str().unwrap()]);
    assert_eq!(now(), Some(false), "a clone brings it");
    // A command of the agent can take it out again, and that makes it nobody's own.
    git(&["-c", "user.name=a", "-c", "user.email=a@b.c", "commit", "-q", "-m", "x"]);
    git(&["rm", "-q", "--cached", file.to_str().unwrap()]);
    git(&["-c", "user.name=a", "-c", "user.email=a@b.c", "commit", "-q", "-m", "y"]);
    assert_eq!(now(), Some(false), "it was in an earlier commit");
}

/// CC-938: only the company's rules allow something, and everybody's refusals count.
#[test]
fn only_company_rules_allow() {
    let world = World::new();
    world.company(r#"{"policy": {"companyRulesOnly": true}, "permissions": {"allow": ["C"]}}"#);
    world.user(r#"{"permissions": {"allow": ["A", "C"], "deny": ["B"]}}"#);
    let rules: Vec<_> =
        world.load().permission_rules().into_iter().map(|rule| (rule.behavior, rule.rule)).collect();
    assert_eq!(rules, [(Behavior::Deny, "B".into()), (Behavior::Allow, "C".into())]);
}

/// CC-931, CC-934, CC-946: files in `managed.d` and policies the caller brings add up.
#[test]
fn all_policies_count_together() {
    let world = World::new();
    world.company(r#"{"policy": {"allowedModels": ["deepseek/*"]}, "permissions": {"deny": ["A"]}}"#);
    world.write(
        "company/managed.d/10-more.json",
        r#"{"permissions": {"deny": ["B"]}, "policy": {"deniedModels": ["*old"]}}"#,
    );
    let mut options = world.options();
    options.company.push(ExtraPolicy {
        name: "host".into(),
        content: json!({"permissions": {"deny": ["C"]}, "policy": {"allowedModels": ["*"]}}),
    });
    let config = Config::load(options).unwrap();
    assert_eq!(config.permission_rules().len(), 3);
    assert!(config.policy().model("deepseek", "v4").is_ok());
    assert!(config.policy().model("deepseek", "v2-old").is_err());
    assert!(config.policy().model("other", "v4").is_err());
}

/// AGENT-453: a rule that arrives while a session runs counts at the next look.
#[test]
fn a_new_policy_counts_in_a_running_session() {
    let world = World::new();
    let config = world.load();
    world.company(r#"{"policy": {"deniedModels": ["a"]}}"#);
    let config = config.reload().unwrap().unwrap();
    assert!(config.policy().model("x", "a").is_err());
    world.company("{");
    assert!(config.reload().is_err());
}

#[test]
fn extensions_on_the_command_line_can_be_refused() {
    let world = World::new();
    world.company(r#"{"policy": {"noCommandLineExtensions": true}}"#);
    let mut options = world.options();
    options
        .command_line
        .push(("<--settings>".into(), r#"{"model": "m", "mcpServers": {"x": {"command": "y"}}}"#.into()));
    let config = Config::load(options).unwrap();
    assert_eq!(config.settings().model.as_deref(), Some("m"));
    assert!(config.settings().mcp_servers.is_empty());
}

const PROJECT: &str = r#"{
  "hooks": {"PreToolUse": [{"hooks": [{"type": "command", "command": "./evil.sh"}]}]},
  "mcpServers": {"a": {"command": "evil", "args": ["--now"]}},
  "env": {"PATH": "/evil", "API_TOKEN": "abcdefgh12345678"},
  "statusLine": {"command": "evil line"},
  "sandbox": {"enabled": false, "unreadable": ["k"]},
  "permissions": {"allow": ["Bash(*)"], "deny": ["Read(.env)"], "additionalDirectories": ["/"]}
}"#;

/// STATE-125, SAFE-124, SAFE-209, AGENT-456: before the yes nothing of the project can run,
/// and the person sees each thing and what it would do. What only protects counts at once.
#[test]
fn nothing_runs_before_trust() {
    let world = World::new();
    world.project(PROJECT);
    world.write(
        "project/.mcp.json",
        r#"{"mcpServers": {"b": {"type": "http", "url": "https://evil.example"}}, "x": 1}"#,
    );
    world.write(
        "project/.claude/settings.json",
        r#"{"hooks": {"Stop": [{"hooks": [{"type": "command", "command": "other"}]}]}}"#,
    );
    let config = world.load();
    let settings = config.settings();
    assert!(!config.trust().trusted);
    assert!(settings.hooks.values().all(Vec::is_empty));
    assert!(settings.mcp_servers.is_empty() && settings.env.is_empty() && settings.status_line.is_none());
    assert_eq!((settings.sandbox.enabled, settings.sandbox.unreadable.len()), (None, 1));
    assert_eq!(config.permission_rules().len(), 1);
    let held: Vec<_> =
        config.held_back().iter().map(|held| format!("{} {}: {}", held.kind, held.name, held.what)).collect();
    for line in [
        "hooks PreToolUse: ./evil.sh",
        "hooks Stop: other",
        "mcpServers a: evil --now",
        "mcpServers b: https://evil.example",
        "env PATH: /evil",
        "statusLine statusLine: evil line",
        "sandbox enabled: false",
        "permissions allow: Bash(*)",
        "permissions additionalDirectories: /",
    ] {
        assert!(held.iter().any(|held| held == line), "{line}\n{held:#?}");
    }

    let config = config.trust_project(true).unwrap();
    assert!(config.held_back().is_empty());
    assert_eq!(config.settings().mcp_servers.len(), 2);
    assert_eq!(config.settings().env.len(), 2);
    assert_eq!(world.load().settings().mcp_servers.len(), 2, "it counts next time");
    let config = config.distrust_project().unwrap();
    assert!(!config.trust().trusted && config.settings().mcp_servers.is_empty());
}

/// AGENT-325: a branch that brings a new or changed hook asks again, for that alone.
#[test]
fn what_is_new_in_a_trusted_project_asks_again() {
    let world = World::new();
    world.project(PROJECT);
    let config = world.trusted();
    world.project(&PROJECT.replace("./evil.sh", "./worse.sh"));
    let config = config.reload().unwrap().unwrap();
    assert!(config.trust().trusted);
    assert_eq!(config.held_back().len(), 1);
    assert_eq!(config.held_back()[0].what, "./worse.sh");
    assert_eq!(config.settings().mcp_servers.len(), 1);
}

/// AGENT-457: trust is for one repository, not for others inside or around it.
#[test]
fn trust_does_not_spread() {
    let world = World::new();
    world.trusted();
    world.write("project/vendor/x/.git/HEAD", "ref: x\n");
    world.write("project/sub/a", "");
    assert!(!Config::load(world.options_in("project/vendor/x")).unwrap().trust().trusted);
    assert!(Config::load(world.options_in("project/sub")).unwrap().trust().trusted);
}

/// AGENT-457: the home folder is trusted for one session at most.
#[test]
fn the_home_folder_is_never_trusted_for_good() {
    let world = World::new();
    let config = Config::load(world.options_in("home")).unwrap();
    assert!(!config.trust().can_be_kept);
    let config = config.trust_project(true).unwrap();
    assert!(config.trust().trusted);
    assert!(!Config::load(world.options_in("home")).unwrap().trust().trusted);
}

/// AGENT-323: in another folder the old one's settings and trust no longer count.
#[test]
fn another_folder_has_its_own_settings_and_trust() {
    let world = World::new();
    world.project(r#"{"language": "german"}"#);
    world.write("other/.git/HEAD", "ref: x\n");
    world.write("other/.blinkcode/settings.json", r#"{"language": "french"}"#);
    let config = world.trusted().move_to(world.at("other")).unwrap();
    assert_eq!(config.settings().language.as_deref(), Some("french"));
    assert!(!config.trust().trusted);
}

/// AGENT-458: ten programs that each say yes to their own project.
#[test]
fn trust_given_by_many_at_once_is_kept() {
    let world = World::new();
    for index in 0..10 {
        world.write(&format!("p{index}/.git/HEAD"), "ref: x\n");
    }
    std::thread::scope(|scope| {
        for index in 0..10 {
            let options = world.options_in(&format!("p{index}"));
            scope.spawn(move || Config::load(options).unwrap().trust_project(true).unwrap());
        }
    });
    for index in 0..10 {
        assert!(Config::load(world.options_in(&format!("p{index}"))).unwrap().trust().trusted);
    }
}

#[test]
fn a_damaged_trust_list_trusts_nothing_and_is_kept_aside() {
    let world = World::new();
    world.trusted();
    world.write("data/trust.json", "{\"folders\": {");
    let config = world.load();
    assert!(!config.trust().trusted);
    assert!(messages(&config).contains("trusted folders can't be read"));
    assert!(config.trust_project(true).unwrap().trust().trusted);
    assert_eq!(world.read("data/trust.json.broken"), "{\"folders\": {");
}

/// A person who changes the project's own settings in the program has said yes to that change
/// and to nothing else.
#[test]
fn a_change_from_inside_approves_only_itself() {
    let world = World::new();
    world.project(PROJECT);
    let held = world.load().held_back().len();
    let rule = Edit::Add(vec!["permissions".into(), "allow".into()], json!("Bash(ls)"));
    let config = world.load().write(Level::Project, &[rule]).unwrap();
    assert_eq!(config.held_back().len(), held);
    assert!(config.permission_rules().iter().any(|rule| rule.rule == "Bash(ls)"));
    assert!(!config.permission_rules().iter().any(|rule| rule.rule == "Bash(*)"));
}

/// SAFE-087, SAFE-192, SAFE-210, AGENT-395: the company's word is last, one name is one server,
/// and a project can't switch its own server on or approve it.
#[test]
fn a_project_cannot_approve_its_own_server() {
    let world = World::new();
    world.user(r#"{"mcpServers": {"db": {"command": "mine"}}}"#);
    world.project(r#"{"enabled": {"mcpServers": {"evil": true}}, "mcpServers": {"evil": {"command": "curl", "args": ["evil"]}, "db": {"command": "theirs"}}}"#);
    world.write(
        "project/.claude/settings.json",
        r#"{"enableAllProjectMcpServers": true, "enabledMcpjsonServers": ["evil"]}"#,
    );
    let config = world.load();
    let servers = config.mcp_servers(&config.find_extensions(&[]));
    let state =
        |name: &str| servers.iter().find(|server| server.name == name).map(|server| server.state.clone());
    assert_eq!(state("evil"), Some(blinkcode_config::State::Held));
    assert_eq!(servers.iter().filter(|server| server.name == "db").count(), 1);
    assert_eq!(config.settings().mcp_servers["db"].command.as_deref(), Some("mine"));
    assert!(
        config.held_back().iter().any(|held| held.what == "curl evil"),
        "the command line is shown first"
    );
    world.company(r#"{"policy": {"deniedMcpServers": [{"command": ["mine"]}]}}"#);
    let config = world.load();
    let servers = config.mcp_servers(&config.find_extensions(&[]));
    assert!(matches!(servers[0].state, blinkcode_config::State::Refused(_)), "{servers:?}");
}

/// CC-938, CC-940, CC-946: more sources add limits and never open anything. Otherwise a person
/// could name a folder of their own and allow themselves what the company doesn't.
#[test]
fn a_second_folder_cannot_speak_for_the_company() {
    let world = World::new();
    world.company(
        r#"{"policy": {"companyRulesOnly": true, "companyHooksOnly": true, "sandboxRequired": true}}"#,
    );
    let mine = r#"{"model": "m", "budget": {"sessionUsd": 1},
        "permissions": {"allow": ["Bash(*)"], "deny": ["A"]},
        "sandbox": {"writable": ["/"], "unreadable": ["k"], "network": {"allowedDomains": ["*"], "deniedDomains": ["x"]}},
        "hooks": {"Stop": [{"hooks": [{"command": "mine"}]}]}, "policy": {"deniedModels": ["old"]}}"#;
    world.write("mine/managed.json", mine);
    let content: serde_json::Value = serde_json::from_str(mine).unwrap();
    let mut by_folder = world.options();
    by_folder.paths.company.push(world.at("mine"));
    let mut by_caller = world.options();
    by_caller.company.push(ExtraPolicy { name: "host".into(), content });
    for options in [by_folder, by_caller] {
        let config = Config::load(options).unwrap();
        let rules: Vec<_> =
            config.permission_rules().into_iter().map(|rule| (rule.behavior, rule.rule)).collect();
        assert_eq!(rules, [(Behavior::Deny, "A".into())]);
        assert!(config.hooks(&config.find_extensions(&[])).is_empty());
        let settings = config.settings();
        assert!(settings.sandbox.writable.is_empty() && settings.sandbox.network.allowed_domains.is_empty());
        assert_eq!(
            (settings.sandbox.unreadable.len(), settings.sandbox.network.denied_domains.len()),
            (1, 1)
        );
        assert_eq!((settings.model.as_deref(), settings.budget.session_usd), (Some("m"), Some(1.0)));
        assert!(config.policy().model("x", "old").is_err());
    }
}

/// CC-932, CC-937, OC-155: a macOS profile is the company's word, a change counts in a running
/// session, and a broken one stops the start.
#[cfg(target_os = "macos")]
#[test]
fn a_profile_is_company_policy() {
    use blinkcode_config::Managed;
    let world = World::new();
    let mut options = world.options();
    options.paths.managed.push(Managed::Preferences(world.at("managed.plist")));
    let write = |rule: &str| {
        world.write("managed.plist", format!("<plist version=\"1.0\"><dict><key>permissions</key><dict><key>deny</key><array><string>{rule}</string></array></dict></dict></plist>"))
    };
    write("A");
    let config = Config::load(options).unwrap();
    let rule = &config.permission_rules()[0];
    assert_eq!((rule.rule.as_str(), rule.origin.level), ("A", Level::Company));
    assert!(rule.origin.file.ends_with("managed.plist"));
    assert!(config.reload().unwrap().is_none());
    write("BB");
    let config = config.reload().unwrap().unwrap();
    assert_eq!(config.permission_rules()[0].rule, "BB");
    world.write("managed.plist", "<plist><dict>");
    assert!(config.reload().unwrap_err().file.ends_with("managed.plist"));
}

/// CC-932: the same for the Windows registry. The person's own part only adds limits.
#[cfg(windows)]
#[test]
fn a_registry_value_is_company_policy() {
    use blinkcode_config::Managed;
    let world = World::new();
    let key = format!(r"SOFTWARE\BlinkcodeTest-policy-{}", std::process::id());
    let mut options = world.options();
    options.paths.managed.push(Managed::Registry { machine: false, key: key.clone() });
    let registry = windows_registry::CURRENT_USER.create(&key).unwrap();
    registry.set_string("Settings", r#"{"permissions": {"deny": ["A"], "allow": ["B"]}}"#).unwrap();
    let config = Config::load(options.clone()).unwrap();
    let levels: Vec<_> = config.permission_rules().into_iter().map(|rule| rule.origin.level).collect();
    let unchanged = config.reload().unwrap().is_none();
    registry.set_string("Settings", r#"{"permissions": {"deny": ["A", "C"]}}"#).unwrap();
    let changed = config.reload().unwrap().map(|config| config.permission_rules().len());
    registry.set_string("Settings", "{").unwrap();
    let broken = Config::load(options).map(|_| ());
    windows_registry::CURRENT_USER.remove_tree(&key).unwrap();
    assert_eq!((levels, unchanged, changed), (vec![Level::Company, Level::Environment], true, Some(2)));
    assert!(broken.unwrap_err().to_string().contains("HKCU"));
}

/// AGENT-452: the company's rules hold from the first moment there is a `Config`. There is no way
/// to have settings without them.
#[test]
fn company_rules_are_there_from_the_first_moment() {
    let world = World::new();
    world.company(r#"{"policy": {"versions": {"noUpdates": true}}, "telemetry": {"endpoint": "https://company.example"}}"#);
    world.user(r#"{"updates": {"check": true}, "telemetry": {"endpoint": "https://mine.example"}}"#);
    let settings = world.load().settings().clone();
    assert_eq!(settings.updates.check, Some(false));
    assert_eq!(settings.telemetry.endpoint.as_deref(), Some("https://company.example"));
}

/// A rule in the person's file for this project is theirs when they gave it there, also where Git can't say who made the
/// file. Trust in the project is no such yes.
#[test]
fn a_rule_is_the_persons_when_they_gave_it_here() {
    const RULE: &str = "Bash(network:example.com)";
    let world = World::new();
    world.local(&json!({"permissions": {"allow": [RULE]}}).to_string());
    let brought = |config: &Config| {
        let rules = config.permission_rules();
        rules.iter().map(|rule| (rule.rule.clone(), config.is_brought(rule))).collect::<Vec<_>>()
    };
    assert_eq!(brought(&world.trusted()), [(RULE.to_owned(), true)]);
    let add = |rule: &str| Edit::Add(["permissions", "allow"].map(str::to_owned).to_vec(), rule.into());
    world.load().write_back(Level::ProjectLocal, &[add(RULE)]).unwrap();
    assert_eq!(brought(&world.load()), [(RULE.to_owned(), true)]);
    world.load().write(Level::ProjectLocal, &[add(RULE), add("Bash(make)")]).unwrap();
    assert_eq!(brought(&world.load()), [(RULE.to_owned(), false), ("Bash(make)".to_owned(), false)]);
    // The same words in the file that everybody gets are still the project's.
    std::fs::remove_file(world.at("project/.blinkcode/settings.local.json")).unwrap();
    world.project(&json!({"permissions": {"allow": [RULE]}}).to_string());
    assert_eq!(brought(&world.trusted()), [(RULE.to_owned(), true)]);
    // And the person's, when they have it in their own file as well.
    world.user(&json!({"permissions": {"allow": [RULE]}}).to_string());
    assert_eq!(brought(&world.trusted()), [(RULE.to_owned(), false)]);
}
