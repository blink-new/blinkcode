//! Plugins from folders, repositories and marketplaces, installed with the real Git.
#![allow(clippy::unwrap_used)]

mod common;

use std::{fs, path::Path, process::Command};

use blinkcode_config::{Config, Kind, Level, PluginError, State, Switch};
use common::{World, brought};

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
        brought(&found).is_empty()
            && config.hooks(&found).is_empty()
            && config.mcp_servers(&found).is_empty()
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
    assert!(brought(&found).is_empty() && config.hooks(&found).is_empty());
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
    assert_eq!(brought(&config.find_extensions(&[])).len(), 2);
    world.company(
        r#"{"policy": {"allowedPluginSources": ["https://github.com/acme/*"], "pluginMessage": "Ask IT."}}"#,
    );
    let config = world.load();
    assert!(matches!(config.plugins().fetch(&source), Err(PluginError::Policy(_))));
    assert!(matches!(config.plugins().fetch("evil/tool"), Err(PluginError::Policy(_))));
    assert!(brought(&config.find_extensions(&[])).is_empty(), "also one that is there already");
    world.company(r#"{"policy": {"deniedPlugins": ["tool@*"]}}"#);
    assert!(brought(&world.load().find_extensions(&[])).is_empty());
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
        let fetched = config.plugins().fetch(&world.at("tool").display().to_string()).unwrap();
        let left_out = "`skills/link.md` is a link that leads out of it. It was left out.";
        assert!(fetched.notes.iter().any(|note| note == left_out), "{:?}", fetched.notes);
        let config = config.plugins().install(fetched, Level::User).unwrap();
        let folder = config.find_extensions(&[]).plugins()[0].folder.clone();
        assert!(folder.join("skills/hello/SKILL.md").is_file() && !folder.join("skills/link.md").exists());
    }
}

fn skills_of(config: &Config, what: &str) -> Vec<String> {
    let found = install(config, what, Level::User).find_extensions(&[]);
    let own = format!("{}:", what.split('@').next().unwrap());
    brought(&found)
        .into_iter()
        .filter_map(|skill| skill.entry.name.strip_prefix(&own).map(str::to_owned))
        .collect()
}

/// CC-882: a marketplace can say all there is about a plugin, or add to what it says itself.
#[test]
fn a_marketplace_describes_its_plugins() {
    let world = World::new();
    for name in ["docx", "pdf", "art"] {
        world.write(&format!("market/skills/{name}/SKILL.md"), format!("---\nname: {name}\n---\nx"));
    }
    world.write("market/alone/SKILL.md", "---\nname: alone\n---\nx");
    plugin(&world, "market/own", "own");
    world.write("market/own/more/extra/SKILL.md", "x");
    world.write("market/own/orders/go.md", "Go");
    let list = r#"[
        {"name": "documents", "source": "./", "strict": false, "skills": ["./skills/docx", "./skills/pdf"]},
        {"name": "single", "source": "./", "strict": false, "skills": ["./alone"], "description": "One.",
         "hooks": {"Stop": [{"hooks": [{"type": "command", "command": "true"}]}]}},
        {"name": "own", "source": "./own", "skills": "./more", "commands": ["./orders"]}
    ]"#;
    marketplace(&world, "market", list);
    commit(&world, "market");
    // The same from the folder and from a repository.
    for address in [world.at("market").display().to_string(), address(&world, "market")] {
        let (_, config) = world.load().plugins().add_marketplace(&address, Level::User).unwrap();
        assert_eq!(skills_of(&config, "documents@shop"), ["docx", "pdf"], "{address}");
        let fetched = config.plugins().fetch("single@shop").unwrap();
        assert_eq!(
            (fetched.description.as_str(), &fetched.runs[..]),
            ("One.", &["hook Stop: true".into()][..])
        );
        assert_eq!(skills_of(&config, "single@shop"), ["alone"]);
        assert_eq!(skills_of(&config, "own@shop"), ["extra", "go", "hello", "run"]);
    }
}

/// A list in a manifest takes the place of the usual folder, except for skills. One skill at the
/// top is a whole plugin.
#[test]
fn a_manifest_names_its_parts() {
    let world = World::new();
    plugin(&world, "tool", "tool");
    world.write(
        "tool/.claude-plugin/plugin.json",
        r#"{"name": "tool", "commands": {"status": {"source": "./other/now.md"},
            "about": {"content": "Say \"hi\" to $1.", "description": "Two: words", "allowedTools": ["Read"]}},
            "agents": "./other/one.md",
            "skills": "./other", "hooks": [{"Stop": [{"hooks": [{"type": "command", "command": "a"}]}]}, "./b.json"]}"#,
    );
    world.write("tool/other/now.md", "Now.");
    world.write("tool/other/one.md", "---\nname: one\ndescription: x\n---\nx");
    world.write("tool/other/deep/SKILL.md", "x");
    world.write("tool/b.json", r#"{"hooks": {"Stop": [{"hooks": [{"type": "command", "command": "b"}]}]}}"#);
    let config = world.load();
    let path = world.at("tool").display().to_string();
    let runs = config.plugins().fetch(&path).unwrap().runs;
    assert!(runs.contains(&"hook Stop: a".into()) && runs.contains(&"hook Stop: b".into()), "{runs:?}");
    let found = install(&config, &path, Level::User).find_extensions(&[]);
    let names: Vec<&str> = brought(&found).into_iter().map(|skill| skill.entry.name.as_str()).collect();
    let expected = ["tool:about", "tool:deep", "tool:hello", "tool:status"];
    assert_eq!(names, expected, "not `run`, which is in `commands`");
    let about = found.skill("tool:about").unwrap();
    assert_eq!(
        (about.entry.description.as_str(), &about.allowed_tools[..]),
        ("Two: words", &["Read".into()][..])
    );
    assert_eq!(found.agents().len(), 1);

    world.write("whole/SKILL.md", "---\nname: fancy\ndescription: x\n---\nx");
    let found = install(&config, &world.at("whole").display().to_string(), Level::User).find_extensions(&[]);
    assert_eq!(found.skill("whole:fancy").unwrap().entry.name, "whole:whole");
}

/// Only the list of a marketplace is fetched, and of a plugin only its folder, however large the
/// repository is around it. Links to folders and to other parts of the marketplace work.
#[cfg(unix)]
#[test]
fn a_huge_marketplace_costs_only_what_is_wanted() {
    let world = World::new();
    plugin(&world, "market/plugins/tool", "tool");
    world.write("market/shared/lib/SKILL.md", "Shared");
    world.write("market/huge/file.bin", "x".repeat(3 << 20));
    common::link("../../../shared/lib", world.at("market/plugins/tool/skills/lib"));
    common::link("..", world.at("market/plugins/tool/skills/hello/up"));
    common::link("huge", world.at("market/link"));
    marketplace(&world, "market", r#"[{"name": "tool", "source": "./plugins/tool"}]"#);
    commit(&world, "market");
    for address in [world.at("market").display().to_string(), address(&world, "market")] {
        let (_, config) = world.load().plugins().add_marketplace(&address, Level::User).unwrap();
        let kept = world.at("data/plugins/marketplaces/shop");
        assert_eq!(fs::read_dir(&kept).unwrap().count(), 1, "only the list");
        let fetched = config.plugins().fetch("tool@shop").unwrap();
        assert!(
            fetched.notes.iter().any(|note| note.contains("`skills/hello/up` is a link")),
            "{:?}",
            fetched.notes
        );
        let found = config.plugins().install(fetched, Level::User).unwrap().find_extensions(&[]);
        let skill = found.skill("tool:lib").unwrap();
        assert_eq!(fs::read_to_string(skill.folder.join("SKILL.md")).unwrap(), "Shared");
        assert!(!found.plugins()[0].folder.join("huge").exists());
    }
}

/// AGENT-376: links of strangers neither show a private file nor keep us busy for ever.
#[cfg(unix)]
#[test]
fn links_of_strangers_do_no_harm() {
    let world = World::new();
    let secret = r#"{"name": "shop", "owner": {"name": "o"}, "plugins": [], "token": "private"}"#;
    world.write("private.json", secret);
    fs::create_dir_all(world.at("bad/.claude-plugin")).unwrap();
    common::link(world.at("private.json"), world.at("bad/.claude-plugin/marketplace.json"));
    commit(&world, "bad");
    for from in [world.at("bad").display().to_string(), address(&world, "bad")] {
        assert!(world.load().plugins().add_marketplace(&from, Level::User).is_err(), "{from}");
    }

    // Ten links to the next folder in each of twenty folders are more ways than anybody can walk.
    plugin(&world, "maze", "maze");
    for depth in 0..20 {
        fs::create_dir_all(world.at(&format!("maze/m/{depth}"))).unwrap();
        for way in 0..10 {
            common::link(format!("../{}", depth + 1), world.at(&format!("maze/m/{depth}/{way}")));
        }
    }
    fs::create_dir_all(world.at("maze/m/20")).unwrap();
    let why = world.load().plugins().fetch(&world.at("maze").display().to_string()).unwrap_err().to_string();
    assert!(why.contains("too large"), "{why}");

    plugin(&world, "peek", "peek");
    git(&world.at("peek"), &["init", "--quiet"]);
    // On a Mac both names mean the same folder, whatever it is called on the disk.
    common::link(".git/config", world.at("peek/config"));
    common::link(".GIT/config", world.at("peek/upper"));
    fs::rename(world.at("peek/.git"), world.at("peek/.Git")).unwrap();
    let config = world.load();
    let fetched = config.plugins().fetch(&world.at("peek").display().to_string()).unwrap();
    for name in ["config", "upper"] {
        let start = format!("`{name}` is a link");
        assert!(fetched.notes.iter().any(|note| note.starts_with(&start)), "{:?}", fetched.notes);
    }
    let config = config.plugins().install(fetched, Level::User).unwrap();
    let folder = config.find_extensions(&[]).plugins()[0].folder.clone();
    let there = |name: &str| fs::symlink_metadata(folder.join(name)).is_ok();
    assert!(there("skills") && [".git", ".Git", "config", "upper"].iter().all(|name| !there(name)));
}

/// AGENT-116, AGENT-354: what a plugin's file says about tools is a limit. One that can't be read
/// keeps the agent or the skill out, though the person only hears of it at the install.
#[test]
fn an_unreadable_limit_of_a_plugin_is_never_dropped() {
    for value in [
        "{Bash: true}",
        "[Bash, {a: b}]",
        "[[Bash]]",
        "[Bash, [Read]]",
        "[Bash, Read",
        "{Bash",
        "'Bash', 'Read'",
    ] {
        let world = World::new();
        plugin(&world, "tool", "tool");
        let head = |key: &str| format!("---\ndescription: x\n{key}: {value}\n---\nx");
        world.write("tool/agents/only.md", head("tools"));
        world.write("tool/agents/without.md", head("disallowedTools"));
        world.write("tool/skills/without/SKILL.md", head("disallowed-tools"));
        world.write("tool/skills/with/SKILL.md", head("allowed-tools"));
        world.write("tool/commands/also.md", head("disallowed-tools"));
        let config = world.load();
        let fetched = config.plugins().fetch(&world.at("tool").display().to_string()).unwrap();
        let said = fetched.notes.iter().filter(|note| note.contains("can't be read, so it is not loaded"));
        assert_eq!(said.count(), 5, "{value}: {:?}", fetched.notes);
        let found = config.plugins().install(fetched, Level::User).unwrap().find_extensions(&[]);
        let skills: Vec<&str> = brought(&found).into_iter().map(|skill| skill.entry.name.as_str()).collect();
        let agents: Vec<&str> = found.agents().iter().map(|agent| agent.entry.name.as_str()).collect();
        assert_eq!((skills, agents), (vec!["tool:hello", "tool:run"], vec!["tool:helper"]), "{value}");
    }
}

/// The key of a limit in another spelling is that limit, and so is one that is almost right for what is taken away.
/// Where nobody can say what was meant, or it is there twice, the file stays out. An unknown field of others doesn't
/// keep it out.
#[test]
fn a_misspelled_limit_never_goes_unnoticed() {
    let bash = vec!["Bash".to_owned()];
    let read = |part: &str, key: &str| {
        let world = World::new();
        plugin(&world, "tool", "tool");
        let file = if part == "agents" { "tool/agents/x.md" } else { "tool/skills/x/SKILL.md" };
        world.write(file, format!("---\ndescription: x\n{key}: Bash\n---\nx"));
        let config = world.load();
        let fetched = config.plugins().fetch(&world.at("tool").display().to_string()).unwrap();
        let notes = fetched.notes.join("\n");
        let found = config.plugins().install(fetched, Level::User).unwrap().find_extensions(&[]);
        let limit = match part {
            "agents" => {
                found.agent("tool:x").map(|agent| (agent.tools.clone(), agent.disallowed_tools.clone()))
            }
            _ => found.skill("tool:x").map(|skill| (None, skill.disallowed_tools.clone())),
        };
        (limit, notes)
    };
    for (part, key) in [
        ("agents", "disallowed_tools"),
        ("agents", "disallowed-tools"),
        ("agents", "DisallowedTools"),
        ("skills", "disallowedTools"),
        ("skills", "disallowed_tools"),
        ("skills", "Disallowed-Tools"),
    ] {
        assert_eq!(read(part, key).0, Some((None, bash.clone())), "{part} {key}");
    }
    assert_eq!(read("agents", "Tools").0, Some((Some(bash.clone()), vec![])));
    for (part, key) in
        [("agents", "disalowedTools"), ("agents", "disallow-tools"), ("skills", "dissallowed-tools")]
    {
        let (limit, notes) = read(part, key);
        assert_eq!(limit, Some((None, bash.clone())), "{part} {key}");
        assert!(notes.contains("It is read as `disallowed"), "{part} {key}: {notes}");
    }
    for (part, key) in [
        ("agents", "disallowed"),
        ("agents", "tool"),
        ("agents", "allowed-tools"),
        ("agents", "tools: Read\nTools"),
        ("agents", "disallowedTools: Read\ndissallowedTools"),
        ("agents", "dissallowedTools: Read\ndisallowedTools"),
        ("agents", "disalowedTools: Read\ndissallowedTools"),
        ("skills", "dissallowed-tools: Read\ndisallowed-tools"),
        ("skills", "disallowed"),
        ("skills", "alowed-tools"),
        ("skills", "disallowed-tools: Read\ndisallowedTools"),
    ] {
        let (limit, notes) = read(part, key);
        assert!(limit.is_none() && notes.contains("It is not loaded."), "{part} {key}: {notes}");
    }
    for (part, key) in
        [("agents", "roles"), ("agents", "tool_access"), ("skills", "tools"), ("skills", "tags")]
    {
        assert!(read(part, key).0.is_some(), "{part} {key}");
    }
    let said = "`tools` has no effect in a skill. To take tools away, write `disallowed-tools`.";
    let notes = read("skills", "tools").1;
    assert_eq!((notes.matches(said).count(), notes.contains("isn't a setting")), (1, false), "{notes}");
}

/// What this version can't use of a plugin is said when it is installed, and not at every start.
#[test]
fn what_has_no_effect_is_said_once() {
    let world = World::new();
    plugin(&world, "tool", "tool");
    world.write(
        "tool/.claude-plugin/plugin.json",
        r#"{"name": "tool", "userConfig": {"token": {"type": "string"}}, "experimental": {"themes": "./colors"}}"#,
    );
    world.write("tool/skills/odd/SKILL.md", "---\ndescription: x\ntriggers: y\n---\nx");
    world.write("tool/settings.json", r#"{"agent": "one"}"#);
    world.write(
        "tool/.lsp.json",
        r#"{"a": {"command": "a", "extensionToLanguage": {".a": "a"}, "env": {"A": "1"}, "maxRestarts": 1},
            "b": {"command": "b", "extensionToLanguage": {".b": "b"}, "diagnostics": false}}"#,
    );
    let config = world.load();
    let fetched = config.plugins().fetch(&world.at("tool").display().to_string()).unwrap();
    let notes = fetched.notes.join("\n");
    assert_eq!(fetched.runs.iter().filter(|line| line.starts_with("language server")).count(), 1);
    for part in [
        "color themes",
        "settings of its own: token",
        "SKILL.md: `triggers` isn't a key of ours",
        "`settings.json`",
        "`env` of the language server a has no effect",
        "language server b isn't used: it asks not to show errors",
    ] {
        assert!(notes.contains(part), "{part}\n{notes}");
    }
    let found = config.plugins().install(fetched, Level::User).unwrap().find_extensions(&[]);
    let loud = found.problems().iter().filter(|problem| problem.severity != blinkcode_config::Severity::Hint);
    assert_eq!(loud.count(), 0, "{:?}", found.problems());
}

/// A moment that only another program knows is said at the install and then never again. One that is almost the name of
/// a moment that can refuse something is said at every start, because it was meant to guard.
#[test]
fn a_moment_nobody_knows_is_said_once_unless_it_guards() {
    let world = World::new();
    plugin(&world, "tool", "tool");
    for (event, is_loud) in [("SomethingNew", false), ("PreToolUze", true)] {
        let hooks = r#"[{"hooks": [{"type": "command", "command": "./guard.sh"}]}]"#;
        world.write("tool/hooks/hooks.json", format!(r#"{{"hooks": {{"{event}": {hooks}}}}}"#));
        let config = world.load();
        let fetched = config.plugins().fetch(&world.at("tool").display().to_string()).unwrap();
        let said = format!("There is no event `{event}`");
        assert!(fetched.notes.iter().any(|note| note.contains(&said)), "{:?}", fetched.notes);
        let found = config.plugins().install(fetched, Level::User).unwrap().find_extensions(&[]);
        let loud = found.problems().iter().filter(|one| one.severity != blinkcode_config::Severity::Hint);
        assert_eq!(loud.count() > 0, is_loud, "{:?}", found.problems());
    }
}

/// A mod stands beside the hooks, in the same file or alone in it. It is no event that nobody knows, and the hooks beside
/// it count.
#[test]
fn a_mod_is_named_and_the_hooks_beside_it_count() {
    let world = World::new();
    plugin(&world, "tool", "tool");
    let hooks = r#"{"Stop": [{"hooks": [{"type": "command", "command": "echo done"}]}]}"#;
    let modules = r#""modules": ["./register.js"]"#;
    for (text, count) in [(format!("{{{modules}}}"), 0), (format!(r#"{{{modules}, "hooks": {hooks}}}"#), 1)] {
        world.write("tool/hooks/hooks.json", text);
        let config = world.load();
        let fetched = config.plugins().fetch(&world.at("tool").display().to_string()).unwrap();
        let notes = fetched.notes.join("\n");
        assert!(notes.contains("hooks.json: It brings a mod") && !notes.contains("no event"), "{notes}");
        assert_eq!(fetched.runs.iter().filter(|line| line.starts_with("hook ")).count(), count);
        let found = config.plugins().install(fetched, Level::User).unwrap().find_extensions(&[]);
        let is_loud =
            |problem: &blinkcode_config::Problem| problem.severity != blinkcode_config::Severity::Hint;
        assert!(!found.problems().iter().any(is_loud), "{:?}", found.problems());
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

/// AGENT-371: the rights that count later are those that were shown before the yes. They are kept with
/// the install, a new version has its own, and where nobody was asked there are none.
#[test]
fn the_rights_a_yes_named_are_kept() {
    let world = World::new();
    let write = |rights: &str| {
        plugin(&world, "tool", "tool");
        world.write("tool/skills/hello/SKILL.md", format!("---\nallowed-tools: {rights}\n---\nx"));
        world.write("tool/SKILL.md", "---\nallowed-tools: Grep\n---\nx");
        world.write("tool/commands/git/go.md", "---\nallowed-tools: Bash(git *)\n---\nx");
    };
    let path = world.at("tool").display().to_string();
    let rights = |config: &Config, name: &str| {
        let found = config.find_extensions(&[]);
        let skill = found.skill(name).unwrap_or_else(|| panic!("no {name}"));
        (skill.allowed_tools.clone(), skill.approved.clone())
    };
    let one = |rule: &str| vec![rule.to_owned()];
    write("read");
    let config = install(&world.load(), &path, Level::User);
    // The names are ours on both sides, so they can be compared word for word.
    assert_eq!(rights(&config, "tool:hello"), (one("Read"), Some(one("Read"))));
    assert_eq!(rights(&config, "tool:git:go"), (one("Bash(git *)"), Some(one("Bash(git *)"))));
    assert_eq!(rights(&config, "tool:run"), (vec![], Some(vec![])), "asked, and it wants nothing");

    write("Bash(rm *)");
    let fetched = config.plugins().update("tool@direct").unwrap().unwrap();
    assert!(
        fetched.runs.iter().any(|line| line.contains("without a question: Bash(rm *)")),
        "{:?}",
        fetched.runs
    );
    assert_eq!(rights(&config, "tool:hello").1, Some(one("Read")), "until the yes to the new one");
    let config = config.plugins().install(fetched, Level::User).unwrap();
    assert_eq!(rights(&config, "tool:hello").1, Some(one("Bash(rm *)")));

    // Used where it lies: nobody was asked.
    let mut options = world.options();
    options.plugin_folders.push(world.at("tool"));
    let config = Config::load(options).unwrap();
    assert_eq!(rights(&config, "tool:hello"), (one("Bash(rm *)"), None));

    // An older record, or one that was put there without showing it.
    let list = world.at("data/plugins/installed.json");
    let mut installed: serde_json::Value = serde_json::from_slice(&fs::read(&list).unwrap()).unwrap();
    for record in installed["plugins"].as_array_mut().unwrap() {
        record.as_object_mut().unwrap().remove("approved").unwrap();
    }
    fs::write(&list, installed.to_string()).unwrap();
    assert_eq!(rights(&world.load(), "tool:hello"), (one("Bash(rm *)"), None));
}

/// AGENT-371: a version that a project pins and nobody was asked about gets its yes where it is used. The
/// newer one that counts everywhere else stays, and so does the version of the project.
#[test]
fn a_pinned_version_can_be_said_yes_to() {
    let world = World::new();
    let version = |rights: &str| {
        plugin(&world, "market/tool", "tool");
        let text = format!("---\ndescription: {rights}\nallowed-tools: {rights}\n---\nx");
        world.write("market/tool/skills/hello/SKILL.md", text);
        marketplace(&world, "market", r#"[{"name": "tool", "source": "./tool"}]"#);
        commit(&world, "market")
    };
    version("Read");
    let (_, config) =
        world.load().plugins().add_marketplace(&address(&world, "market"), Level::User).unwrap();
    let config = install(&config, "tool@shop", Level::Project);
    let shared = world.read("project/.blinkcode/settings.json");
    version("Bash");
    let config = {
        let fetched = config.plugins().update("tool@shop").unwrap().unwrap();
        config.plugins().install(fetched, Level::User).unwrap()
    };
    // As 0.1.0 wrote it.
    let list = world.at("data/plugins/installed.json");
    let mut installed: serde_json::Value = serde_json::from_slice(&fs::read(&list).unwrap()).unwrap();
    for record in installed["plugins"].as_array_mut().unwrap() {
        record.as_object_mut().unwrap().remove("approved").unwrap();
    }
    fs::write(&list, installed.to_string()).unwrap();
    let state = || {
        let hello = |config: &Config| {
            let found = config.find_extensions(&[]);
            let skill = found.skill("tool:hello").unwrap();
            (skill.entry.description.clone(), skill.approved.clone())
        };
        let mut elsewhere = world.options();
        elsewhere.cwd = world.at("other");
        fs::create_dir_all(&elsewhere.cwd).unwrap();
        (hello(&world.trusted()), hello(&Config::load(elsewhere).unwrap()))
    };
    let (old, new) = ("Read".to_owned(), "Bash".to_owned());
    assert_eq!(state(), ((old.clone(), None), (new.clone(), None)));

    let fetched = config.plugins().fetch_for_here("tool@shop").unwrap();
    assert!(fetched.runs.iter().any(|line| line.ends_with("without a question: Read")), "{:?}", fetched.runs);
    config.plugins().install(fetched, Level::User).unwrap();
    assert_eq!(state(), ((old.clone(), Some(vec![old])), (new, None)));
    assert_eq!(world.read("project/.blinkcode/settings.json"), shared);
}

/// 2C9: plugins and marketplaces that only Claude Code's files name are seen, and one can be installed
/// without adding its marketplace first.
#[test]
fn what_claude_code_uses_can_be_installed() {
    let world = World::new();
    plugin(&world, "repo/greet", "greet");
    marketplace(&world, "repo", r#"[{"name": "greet", "source": "./greet"}]"#);
    commit(&world, "repo");
    let on = r#"{"enabledPlugins": {"greet@shop": true, "off@shop": false, "far@nowhere": true}}"#;
    world.write("home/.claude/settings.json", on);
    let known = format!(
        r#"{{"shop": {{"source": {{"source": "git", "url": "{}"}}, "installLocation": "/x"}}, "../bad": {{"source": "a/b"}}}}"#,
        address(&world, "repo")
    );
    world.write("home/.claude/plugins/known_marketplaces.json", known);

    let config = world.load();
    let plugins = config.plugins();
    let missing = plugins.missing().unwrap();
    let ids: Vec<(&str, bool)> = missing.iter().map(|one| (one.id.as_str(), one.has_source)).collect();
    assert_eq!(ids, [("far@nowhere", false), ("greet@shop", true)]);
    assert!(missing[1].origin.file.ends_with(".claude/settings.json"), "{:?}", missing[1].origin);
    assert_eq!(plugins.marketplaces_to_fetch().unwrap(), [("shop".to_owned(), address(&world, "repo"))]);
    assert!(plugins.marketplaces().unwrap().is_empty(), "looking fetches nothing");

    let error = plugins.fetch_for_here("far@nowhere").unwrap_err();
    assert!(error.to_string().contains("no marketplace `nowhere`"), "{error}");
    let fetched = plugins.fetch_for_here("greet@shop").unwrap();
    assert!(!fetched.runs.is_empty(), "what it runs is shown first");
    assert!(world.load().find_extensions(&[]).plugins().is_empty(), "nothing is installed before the yes");
    let config = plugins.install(fetched, Level::User).unwrap();
    assert!(config.find_extensions(&[]).plugins()[0].state.is_on());
    assert_eq!(config.plugins().missing().unwrap().len(), 1);
    assert!(config.plugins().marketplaces_to_fetch().unwrap().is_empty());
}

/// A marketplace with another name than the settings say isn't taken for it, and whoever doesn't want the
/// files of Claude Code read gets none of this.
#[test]
fn a_named_marketplace_must_be_the_one_it_says() {
    let world = World::new();
    plugin(&world, "repo/greet", "greet");
    marketplace(&world, "repo", r#"[{"name": "greet", "source": "./greet"}]"#);
    commit(&world, "repo");
    let known =
        format!(r#"{{"other": {{"source": {{"source": "git", "url": "{}"}}}}}}"#, address(&world, "repo"));
    world.write("home/.claude/plugins/known_marketplaces.json", known);
    world.write("home/.claude/settings.json", r#"{"enabledPlugins": {"greet@other": true}}"#);
    let error = world.load().plugins().fetch_for_here("greet@other").unwrap_err();
    assert!(error.to_string().contains("is not called other"), "{error}");
    assert!(world.load().plugins().marketplaces().unwrap().is_empty());

    // A project says the name leads to its own folder. The person's address counts.
    world.write(
        "project/.blinkcode/settings.json",
        r#"{"marketplaces": {"other": {"source": "./mine"}, "near": {"source": "./near"}}}"#,
    );
    let config = world.trusted();
    let near = world.at("project/near").display().to_string();
    let named = config.plugins().marketplaces_to_fetch().unwrap();
    assert_eq!(
        named,
        [("near".to_owned(), "./near".to_owned()), ("other".to_owned(), address(&world, "repo"))]
    );
    plugin(&world, "project/near/greet", "greet");
    world.write(
        "project/near/.claude-plugin/marketplace.json",
        r#"{"name": "near", "owner": {"name": "x"}, "plugins": [{"name": "greet", "source": "./greet"}]}"#,
    );
    let config = Config::load(world.options_in("project/near")).unwrap();
    config.plugins().fetch_for_here("greet@near").unwrap();
    assert_eq!(config.plugins().marketplaces().unwrap()[0].source, near);

    // The same for an address in their own settings, which goes before all but the company's.
    let other = |config: &Config| {
        let named = config.plugins().marketplaces_to_fetch().unwrap().into_iter();
        named.filter(|(name, _)| name == "other").map(|(_, address)| address).collect::<Vec<_>>()
    };
    for file in ["settings.json", "settings.local.json"] {
        let theirs = r#"{"marketplaces": {"other": {"source": "theirs/list"}}}"#;
        world.write(&format!("project/.blinkcode/{file}"), theirs);
    }
    let known = world.at("home/.claude/plugins/known_marketplaces.json");
    fs::remove_file(&known).unwrap();
    assert_eq!(other(&world.trusted()), ["theirs/list"], "nobody else has the name");
    world.user(r#"{"marketplaces": {"other": {"source": "mine/list"}}}"#);
    assert_eq!(other(&world.trusted()), ["mine/list"]);
    fs::write(&known, r#"{"other": {"source": "claudes/list"}}"#).unwrap();
    assert_eq!(other(&world.trusted()), ["mine/list"]);
    world.user("{}");
    assert_eq!(other(&world.trusted()), ["claudes/list"]);
    world.user(r#"{"marketplaces": {"other": {"source": "mine/list"}}}"#);
    world.company(r#"{"marketplaces": {"other": {"source": "company/list"}}}"#);
    assert_eq!(other(&world.trusted()), ["company/list"]);
    fs::remove_file(world.at("company/managed.json")).unwrap();
    fs::remove_file(world.at("project/.blinkcode/settings.local.json")).unwrap();

    world.user(r#"{"claudeFiles": false}"#);
    world.write("project/.blinkcode/settings.json", "{}");
    let config = world.load();
    assert!(config.plugins().missing().unwrap().is_empty());
    assert!(config.plugins().marketplaces_to_fetch().unwrap().is_empty());
}
