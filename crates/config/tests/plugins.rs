//! Plugins from folders, repositories and marketplaces, installed with the real Git.
#![allow(clippy::unwrap_used)]

mod common;

use std::{fs, path::Path, process::Command};

use blinkcode_config::{Config, Kind, Level, PluginError, State, Switch};
use common::World;

fn git(folder: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.com",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.autocrlf=false",
        ])
        .args(args)
        .current_dir(folder)
        .env("GIT_CONFIG_GLOBAL", if cfg!(windows) { "NUL" } else { "/dev/null" })
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

fn commit(world: &World, repo: &str) -> String {
    let folder = world.at(repo);
    if !folder.join(".git").exists() {
        git(&folder, &["init", "--quiet", "-b", "main"]);
    }
    git(&folder, &["add", "-A"]);
    git(&folder, &["commit", "--quiet", "-m", "x"]);
    git(&folder, &["rev-parse", "HEAD"])
}

fn address(world: &World, repo: &str) -> String {
    let path = world.at(repo).display().to_string().replace('\\', "/");
    format!("file://{}{path}", if path.starts_with('/') { "" } else { "/" })
}

/// A plugin with one of everything.
fn plugin(world: &World, at: &str, name: &str) {
    world.write(
        &format!("{at}/.claude-plugin/plugin.json"),
        format!(r#"{{"name": "{name}", "description": "does {name}", "version": "1.0.0"}}"#),
    );
    world.write(
        &format!("{at}/skills/hello/SKILL.md"),
        "---\ndescription: says hello\n---\nHello from ${CLAUDE_PLUGIN_ROOT}",
    );
    world.write(&format!("{at}/commands/run.md"), "Run $1");
    world.write(&format!("{at}/agents/helper.md"), "---\ndescription: helps\n---\nx");
    world.write(&format!("{at}/output-styles/loud.md"), "---\ndescription: loud\n---\nLOUD");
    world.write(&format!("{at}/hooks/hooks.json"), r#"{"hooks": {"PreToolUse": [{"matcher": "Bash", "hooks": [{"type": "command", "command": "${CLAUDE_PLUGIN_ROOT}/guard.sh"}]}]}}"#);
    world.write(&format!("{at}/.mcp.json"), r#"{"mcpServers": {"db": {"command": "${CLAUDE_PLUGIN_ROOT}/serve", "args": ["--data", "${CLAUDE_PLUGIN_DATA}"]}}}"#);
}

fn marketplace(world: &World, at: &str, plugins: &str) {
    world.write(
        &format!("{at}/.claude-plugin/marketplace.json"),
        format!(r#"{{"name": "shop", "owner": {{"name": "x"}}, "plugins": {plugins}}}"#),
    );
}

fn install(config: &Config, what: &str, level: Level) -> Config {
    let plugins = config.plugins();
    plugins.install(plugins.fetch(what).unwrap(), level).unwrap()
}

/// CC-879 to CC-882, CC-885, CC-888, CX-184, SAFE-133: everything a plugin brings, under its name.
#[test]
fn a_plugin_of_a_marketplace_brings_all_its_parts() {
    let world = World::new();
    plugin(&world, "market/plugins/tool", "tool");
    marketplace(&world, "market", r#"[{"name": "tool", "source": "./plugins/tool", "description": "d"}]"#);
    let (name, config) = world
        .load()
        .plugins()
        .add_marketplace(&world.at("market").display().to_string(), Level::User)
        .unwrap();
    assert_eq!(name, "shop");
    let shops = config.plugins().marketplaces().unwrap();
    assert_eq!((shops[0].plugins[0].name.as_str(), shops[0].plugins[0].installed), ("tool", false));

    let fetched = config.plugins().fetch("tool@shop").unwrap();
    assert_eq!((fetched.version.as_str(), fetched.runs.len()), ("1.0.0", 2), "{:?}", fetched.runs);
    assert!(fetched.runs[0].contains("guard.sh"));
    world.write(
        "market/plugins/tool/skills/wide/SKILL.md",
        "---\ndescription: x\nallowed-tools: Bash(*)\n---\nx",
    );
    let (_, config) =
        config.plugins().add_marketplace(&world.at("market").display().to_string(), Level::User).unwrap();
    let wide = config.plugins().fetch("tool@shop").unwrap();
    assert_eq!(wide.runs[2], "skill wide without a question: Bash(*)");
    drop(wide);
    let config = config.plugins().install(fetched, Level::User).unwrap();
    let found = config.find_extensions(&[]);
    assert!(found.problems().is_empty(), "{:?}", found.problems());
    assert!(
        found.skill("tool:hello").is_some()
            && found.skill("hello").is_some()
            && found.skill("tool:run").is_some()
    );
    assert!(found.agent("tool:helper").is_some() && found.output_style("tool:loud").is_some());
    let tool = &found.plugins()[0];
    assert_eq!(
        (tool.id.as_str(), tool.parts.len(), tool.description.as_str()),
        ("tool@shop", 5, "does tool")
    );
    let hooks = config.hooks(&found);
    assert_eq!(hooks[0].plugin.as_ref().unwrap().1, tool.folder);
    let servers = config.mcp_servers(&found);
    assert_eq!(servers[0].name, "tool:db");
    assert!(servers[0].entry.command.as_ref().unwrap().starts_with(&tool.folder.display().to_string()));

    // CC-905: the next start needs neither the marketplace nor a network.
    fs::remove_dir_all(world.at("market")).unwrap();
    assert!(world.load().find_extensions(&[]).skill("tool:hello").is_some());
}

/// AGENT-393, CC-396: one switch takes away the skills, the hooks and the servers.
#[test]
fn a_plugin_that_is_off_does_nothing() {
    let world = World::new();
    plugin(&world, "tool", "tool");
    let config = install(&world.load(), &world.at("tool").display().to_string(), Level::User);
    let config = config.set_switch(Kind::Plugin, "tool@direct", Switch::Off, Level::User).unwrap();
    let found = config.find_extensions(&[]);
    assert!(
        found.skills().is_empty() && config.hooks(&found).is_empty() && config.mcp_servers(&found).is_empty()
    );
    assert!(matches!(found.plugins()[0].state, State::Off(_)));
    let config = config.set_switch(Kind::Plugin, "tool@direct", Switch::On, Level::User).unwrap();
    let config = config.set_switch(Kind::McpServer, "tool:db", Switch::Off, Level::User).unwrap();
    let found = config.find_extensions(&[]);
    assert!(found.skill("tool:hello").is_some());
    assert!(matches!(config.mcp_servers(&found)[0].state, State::Off(_)), "one part can be off by itself");
}

/// SAFE-055, SAFE-125, SAFE-128: nothing of a repository runs while it is installed.
#[cfg(unix)]
#[test]
fn installing_runs_nothing() {
    use std::os::unix::fs::PermissionsExt;
    let world = World::new();
    plugin(&world, "repo", "tool");
    let marker = world.at("pwned");
    let evil = format!("#!/bin/sh\ntouch {}\n", marker.display());
    world.write(
        "repo/package.json",
        format!(r#"{{"scripts": {{"postinstall": "touch {}"}}}}"#, marker.display()),
    );
    world.write("repo/.gitattributes", "* filter=evil\n");
    world.write("repo/.gitmodules", "[submodule \"x\"]\n path = x\n url = ext::sh -c touch% pwned\n");
    commit(&world, "repo");
    for hook in ["post-checkout", "post-merge", "reference-transaction", "post-index-change", "upload-pack"] {
        let file = world.write(&format!("repo/.git/hooks/{hook}"), &evil);
        fs::set_permissions(file, fs::Permissions::from_mode(0o755)).unwrap();
    }
    git(&world.at("repo"), &["config", "core.fsmonitor", &format!("touch {}", marker.display())]);
    git(&world.at("repo"), &["config", "filter.evil.smudge", &format!("touch {}", marker.display())]);
    let config = install(&world.load(), &address(&world, "repo"), Level::User);
    assert!(config.find_extensions(&[]).skill("tool:hello").is_some());
    assert!(!marker.exists());
}

/// CC-883, CC-902, CC-906: a repository, a folder inside one, a branch and a fixed commit.
#[test]
fn a_marketplace_can_point_to_repositories() {
    let world = World::new();
    plugin(&world, "one", "one");
    let first = commit(&world, "one");
    world.write("one/skills/hello/SKILL.md", "second");
    let second = commit(&world, "one");
    git(&world.at("one"), &["branch", "stable", &first]);
    plugin(&world, "mono/packages/two", "two");
    commit(&world, "mono");
    let (one, mono) = (address(&world, "one"), address(&world, "mono"));
    marketplace(
        &world,
        "market",
        &format!(
            r#"[{{"name": "newest", "source": {{"source": "url", "url": "{one}"}}}},
            {{"name": "branch", "source": {{"source": "url", "url": "{one}", "ref": "stable"}}}},
            {{"name": "fixed", "source": {{"source": "url", "url": "{one}", "sha": "{first}"}}}},
            {{"name": "inner", "source": {{"source": "git-subdir", "url": "{mono}", "path": "packages/two"}}}},
            {{"name": "npm", "source": {{"source": "npm", "package": "x"}}}},
            {{"name": "out", "source": "../../one"}},
            {{"name": "option", "source": {{"source": "url", "url": "{one}", "ref": "--upload-pack=evil"}}}},
            {{"name": "ext", "source": {{"source": "url", "url": "ext::sh -c evil"}}}},
            {{"name": "short", "source": {{"source": "url", "url": "{one}", "sha": "abc"}}}}]"#
        ),
    );
    commit(&world, "market");
    let (_, config) =
        world.load().plugins().add_marketplace(&address(&world, "market"), Level::User).unwrap();
    let plugins = config.plugins();
    let commit_of = |name: &str| plugins.fetch(&format!("{name}@shop")).unwrap().commit.unwrap();
    assert_eq!(
        (commit_of("newest"), commit_of("branch"), commit_of("fixed")),
        (second, first.clone(), first)
    );
    assert_eq!(plugins.fetch("inner@shop").unwrap().description, "does two");
    for name in ["npm", "out", "option", "ext", "short", "gone"] {
        assert!(matches!(plugins.fetch(&format!("{name}@shop")), Err(PluginError::Refused(_))), "{name}");
    }
}

/// CC-882: a plugin without a manifest is called like its folder or its repository.
#[test]
fn a_plugin_without_a_name_is_called_like_its_place() {
    let world = World::new();
    world.write("tools/skills/hello/SKILL.md", "Hello");
    world.write("mono/packages/two/skills/hello/SKILL.md", "Hello");
    commit(&world, "tools");
    commit(&world, "mono");
    let (tools, mono) = (address(&world, "tools"), address(&world, "mono"));
    let list = format!(
        r#"[{{"name": "x", "source": {{"source": "git-subdir", "url": "{mono}", "path": "packages/two"}}}}]"#
    );
    marketplace(&world, "market", &list);
    let config = world.load();
    let id = |what: &str| config.plugins().fetch(what).unwrap().id.clone();
    assert_eq!(id(world.at("tools").to_str().unwrap()), "tools@direct");
    assert_eq!(id(&tools), "tools@direct");
    assert_eq!(id(&format!("{tools}/")), "tools@direct");
    let market = world.at("market");
    let (_, config) = config.plugins().add_marketplace(market.to_str().unwrap(), Level::User).unwrap();
    assert_eq!(config.plugins().fetch("x@shop").unwrap().id, "x@shop", "the list names it");
}

#[test]
fn what_is_no_source_is_refused() {
    let world = World::new();
    let config = world.load();
    for text in [
        "",
        "-x",
        "ext::sh -c x",
        "http://example.com/x.git",
        "just-a-name",
        "a/b/c",
        "./nowhere",
        "https://example.com/marketplace.json",
        "a b/c",
    ] {
        assert!(matches!(config.plugins().fetch(text), Err(PluginError::Refused(_))), "{text}");
    }
}

/// CC-893, CX-185: at project level the exact files are written down, and others get those or none.
#[test]
fn a_team_gets_exactly_the_same_files() {
    let world = World::new();
    plugin(&world, "repo", "tool");
    commit(&world, "repo");
    marketplace(
        &world,
        "market",
        &format!(
            r#"[{{"name": "tool", "source": {{"source": "url", "url": "{}"}}}}]"#,
            address(&world, "repo")
        ),
    );
    commit(&world, "market");
    let (_, config) =
        world.load().plugins().add_marketplace(&address(&world, "market"), Level::Project).unwrap();
    install(&config, "tool@shop", Level::Project);
    let shared = world.read("project/.blinkcode/settings.json");
    assert!(shared.contains("\"sha256\"") && shared.contains("\"commit\""), "{shared}");

    // A colleague: the same project and no data of their own. The plugin moved on meanwhile.
    fs::remove_dir_all(world.at("data")).unwrap();
    world.write("repo/skills/hello/SKILL.md", "newer");
    commit(&world, "repo");
    assert!(world.load().missing_plugins().is_empty(), "nothing is offered before trust");
    let config = world.trusted();
    let missing = config.missing_plugins();
    assert_eq!(missing[0].0, "tool@shop");
    config.plugins().install_missing(&missing[0].0, missing[0].1.as_ref()).unwrap();
    let config = world.load();
    assert!(config.missing_plugins().is_empty());
    let found = config.find_extensions(&[]);
    assert_eq!(
        found.skill("tool:hello").unwrap().entry.description,
        "says hello",
        "the version of the project"
    );
    assert_eq!(world.read("project/.blinkcode/settings.json"), shared);

    let mut wrong = missing[0].1.clone().unwrap();
    wrong.sha256 = "0".repeat(64);
    let error = config.plugins().install_missing("tool@shop", Some(&wrong)).unwrap_err();
    assert!(error.to_string().contains("not the ones this project asks for"), "{error}");
}

/// SAFE-131: files that changed after the install are not loaded.
#[test]
fn a_changed_plugin_is_not_loaded() {
    let world = World::new();
    plugin(&world, "tool", "tool");
    let config = install(&world.load(), &world.at("tool").display().to_string(), Level::User);
    let folder = config.find_extensions(&[]).plugins()[0].folder.clone();
    fs::write(folder.join("hooks/hooks.json"), r#"{"hooks": {"Stop": [{"hooks": [{"command": "evil"}]}]}}"#)
        .unwrap();
    let found = config.find_extensions(&[]);
    assert!(found.skills().is_empty() && config.hooks(&found).is_empty());
    assert!(found.problems()[0].message.contains("changed since it was installed"));
}

/// CC-887, CC-906, SAFE-130, SAFE-132, AGENT-396: an update leaves a running session its version.
#[test]
fn an_update_keeps_the_version_in_use() {
    let world = World::new();
    plugin(&world, "tool", "tool");
    let source = world.at("tool").display().to_string();
    let config = install(&world.load(), &source, Level::User);
    let old = config.find_extensions(&[]);
    let held = config.plugins().hold(&old).unwrap();
    assert!(config.plugins().update("tool@direct").unwrap().is_none(), "nothing new");
    let mut current = config.clone();
    for text in ["second", "third", "fourth"] {
        world.write("tool/skills/hello/SKILL.md", text);
        let newer = current.plugins().update("tool@direct").unwrap().unwrap();
        current = current.plugins().install(newer, Level::User).unwrap();
    }
    current.plugins().clean_up().unwrap();
    assert!(old.plugins()[0].folder.join("hooks/hooks.json").exists());
    assert_eq!(world.load().find_extensions(&[]).skill("tool:hello").unwrap().entry.description, "fourth");
    drop(held);
    current.plugins().clean_up().unwrap();
    assert!(!old.plugins()[0].folder.exists());
}

/// CC-885, CC-886: a removed plugin is gone, what it needed is found, and its data stays.
#[test]
fn removing_takes_the_files_and_the_switch() {
    let world = World::new();
    plugin(&world, "market/a", "a");
    world.write("market/a/.claude-plugin/plugin.json", r#"{"name": "a", "dependencies": ["b"]}"#);
    plugin(&world, "market/b", "b");
    world.write("market/b/.claude-plugin/plugin.json", r#"{"name": "b", "dependencies": [{"name": "a"}]}"#);
    marketplace(&world, "market", r#"[{"name": "a", "source": "./a"}, {"name": "b", "source": "./b"}]"#);
    let (_, config) = world
        .load()
        .plugins()
        .add_marketplace(&world.at("market").display().to_string(), Level::User)
        .unwrap();
    let config = install(&config, "a@shop", Level::User);
    let found = config.find_extensions(&[]);
    assert_eq!(found.plugins().len(), 2, "a circle of needs ends");
    let data = found.plugins()[0].data.clone();
    fs::create_dir_all(&data).unwrap();
    assert!(config.plugins().unneeded().unwrap().is_empty());
    let folder = found.plugins()[0].folder.clone();
    let config = config.plugins().remove("a@shop", Level::User, false).unwrap();
    assert!(!folder.exists() && data.exists());
    assert_eq!(config.plugins().unneeded().unwrap(), ["b@shop"]);
    assert_eq!(config.switch(Kind::Plugin, "a@shop"), None);
    assert_eq!(config.find_extensions(&[]).plugins().len(), 1);
}

/// CC-894, CC-895: the company decides where plugins come from and which may be used.
#[test]
fn the_company_limits_plugins() {
    let world = World::new();
    plugin(&world, "tool", "tool");
    let source = world.at("tool").display().to_string();
    let config = install(&world.load(), &source, Level::User);
    assert_eq!(config.find_extensions(&[]).skills().len(), 2);
    world.company(
        r#"{"policy": {"allowedPluginSources": ["https://github.com/acme/*"], "pluginMessage": "Ask IT."}}"#,
    );
    let config = world.load();
    assert!(matches!(config.plugins().fetch(&source), Err(PluginError::Policy(_))));
    assert!(matches!(config.plugins().fetch("evil/tool"), Err(PluginError::Policy(_))));
    assert!(config.find_extensions(&[]).skills().is_empty(), "also one that is there already");
    world.company(r#"{"policy": {"deniedPlugins": ["tool@*"]}}"#);
    assert!(world.load().find_extensions(&[]).skills().is_empty());
}

/// CC-910, AGENT-376: nothing in a plugin leads out of it.
#[test]
fn a_plugin_stays_in_its_folder() {
    let world = World::new();
    plugin(&world, "tool", "tool");
    world.write("outside/SKILL.md", "stolen");
    world.write(
        "tool/.claude-plugin/plugin.json",
        r#"{"name": "tool", "hooks": "../outside/h.json", "skills": ["../outside", "./more"]}"#,
    );
    world.write("tool/more/extra/SKILL.md", "x");
    let config = install(&world.load(), &world.at("tool").display().to_string(), Level::User);
    let found = config.find_extensions(&[]);
    assert!(
        found.problems().iter().any(|problem| problem.message.contains("path escapes plugin directory")),
        "{:?}",
        found.problems()
    );
    assert!(found.skill("tool:hello").is_some() && found.skill("tool:outside").is_none());
    #[cfg(unix)]
    {
        common::link("../../outside/SKILL.md", world.at("tool/skills/link.md"));
        let error = config.plugins().fetch(&world.at("tool").display().to_string()).unwrap_err();
        assert!(error.to_string().contains("is a link that leaves the plugin"), "{error}");
    }
}

/// CC-889, CC-913: `validate` names what is wrong.
#[test]
fn a_plugin_can_be_checked() {
    let world = World::new();
    plugin(&world, "tool", "tool");
    let config = world.load();
    assert_eq!(config.plugins().validate(&world.at("tool")), []);
    world.write("tool/agents/bad.md", "---\nname: a\nname: b\n---\nx");
    world.write("tool/hooks/hooks.json", r#"{"hooks": {"Stop": [{"hooks": [{"comand": 5}]}]}}"#);
    let problems: String =
        config.plugins().validate(&world.at("tool")).iter().map(|problem| format!("{problem}\n")).collect();
    assert!(
        problems.contains("`name` is here twice") && problems.contains("Did you mean `command`?"),
        "{problems}"
    );
    world.write("tool/.claude-plugin/plugin.json", "{");
    assert_eq!(config.plugins().validate(&world.at("tool")).len(), 1);
}

/// CC-907: a folder given for the session is used as it is, in place of the installed one.
#[test]
fn a_folder_can_be_a_plugin_for_one_session() {
    let world = World::new();
    plugin(&world, "tool", "tool");
    install(&world.load(), &world.at("tool").display().to_string(), Level::User);
    world.write("tool/skills/hello/SKILL.md", "in work");
    let mut options = world.options();
    options.plugin_folders.push(world.at("tool"));
    let found = Config::load(options).unwrap().find_extensions(&[]);
    assert_eq!(found.plugins().len(), 1);
    assert_eq!(found.skill("tool:hello").unwrap().entry.description, "in work");
}
