//! Leaving out the files of the person or of the project for one run.

#![allow(clippy::unwrap_used, reason = "only tests use this")]

mod common;

use blinkcode_config::{Behavior, Config, HeldBack, Instructions, Kind, Level, Levels, State, Switch};
use common::World;

/// A person and a project that both bring one of everything.
fn world() -> World {
    let world = World::new();
    world.user(
        r#"{"model": "mine/model", "permissions": {"allow": ["Bash(ls)"], "deny": ["Bash(mine)"]},
        "budget": {"sessionUsd": 5}, "mcpServers": {"mine": {"command": "mine"}}}"#,
    );
    world.project(
        r#"{"model": "project/model", "permissions": {"allow": ["Bash(make)"], "deny": ["Bash(theirs)"],
        "ask": ["Bash(git push)"]}, "budget": {"sessionUsd": 2},
        "hooks": {"Stop": [{"hooks": [{"type": "command", "command": "theirs"}]}]}}"#,
    );
    world.local(r#"{"effort": "low", "permissions": {"deny": ["Bash(private)"]}}"#);
    world.write("project/.mcp.json", r#"{"mcpServers": {"theirs": {"command": "theirs"}}}"#);
    world.write("config/AGENTS.md", "My words.");
    world.write("project/AGENTS.md", "Words of the project.");
    world.write("project/AGENTS.local.md", "My words for the project.");
    for (folder, name) in [("config", "my-skill"), ("project/.blinkcode", "their-skill")] {
        let text = format!("---\nname: {name}\ndescription: Does it.\n---\nDo it.");
        world.write(&format!("{folder}/skills/{name}/SKILL.md"), text);
    }
    world
}

fn load(world: &World, sources: &str) -> Config {
    let mut options = world.options();
    options.levels = Levels::read(sources).unwrap();
    Config::load(options).unwrap()
}

fn rules(config: &Config, behavior: Behavior) -> Vec<String> {
    let rules = config.permission_rules().into_iter().filter(|rule| rule.behavior == behavior);
    let mut rules: Vec<String> = rules.map(|rule| rule.rule).collect();
    rules.sort();
    rules
}

#[test]
fn what_is_left_out_brings_nothing_and_still_protects() {
    let world = world();
    let refused = ["Bash(mine)", "Bash(private)", "Bash(theirs)"];
    // Sources, the model, the words, a skill of theirs, the hooks that wait for a yes.
    for (sources, model, words, skills) in [
        ("user", Some("mine/model"), vec!["My words."], vec!["my-skill"]),
        ("project", Some("project/model"), vec!["Words of the project."], vec!["their-skill"]),
        ("local", None, vec!["My words for the project."], vec![]),
        ("", None, vec![], vec![]),
    ] {
        let config = load(&world, sources);
        // A project's model counts after a yes, and a yes brings back nothing that was left out.
        let trusted = config.trust_project(false).unwrap();
        assert_eq!(trusted.settings().model.as_deref(), model, "{sources}");
        assert_eq!(rules(&config, Behavior::Deny), refused, "{sources}: a refusal always counts");
        assert_eq!(rules(&config, Behavior::Ask), ["Bash(git push)"], "{sources}");
        assert_eq!(config.settings().budget.session_usd, Some(2.0), "{sources}: the smaller budget");
        assert!(rules(&config, Behavior::Allow).iter().all(|rule| sources == "user" && rule == "Bash(ls)"));

        let instructions = Instructions::load(&config, &|_| false);
        let found: Vec<&str> = instructions.files().iter().map(|file| file.text.trim()).collect();
        assert_eq!(found, words, "{sources}");
        let extensions = config.find_extensions(&[]);
        let names: Vec<&str> = extensions.skills().iter().map(|skill| skill.entry.name.as_str()).collect();
        assert_eq!(names, skills, "{sources}");
        let held = [config.held_back(), extensions.held_back(), instructions.held_back()].concat();
        let left_out = |held: &&HeldBack| !config.levels().has(held.origin.level);
        assert_eq!(held.iter().find(left_out), None, "{sources}: nobody is asked about it");
    }
    assert!(!load(&world, "user,project,local").held_back().is_empty());
}

/// Half a file may have lost a refusal, also when nobody wants the rest of it.
#[test]
fn a_mistake_in_a_file_that_is_left_out_makes_the_session_careful() {
    let world = world();
    world.project(r#"{"permissions": {"deny": ["Bash(theirs)"#);
    let config = load(&world, "user");
    assert!(config.cautious() && rules(&config, Behavior::Allow).is_empty());
    assert!(config.problems().iter().any(|problem| problem.origin.file.ends_with("settings.json")));

    world.project(r#"{"modle": "x", "permissions": {"deny": ["Bash(theirs)"]}}"#);
    let config = load(&world, "user");
    assert!(!config.cautious() && config.problems().is_empty(), "{:?}", config.problems());
}

/// It holds for the whole session, also after a file has changed.
#[test]
fn a_change_brings_nothing_back() {
    let world = world();
    let config = load(&world, "user");
    world.project(r#"{"model": "other/model", "permissions": {"deny": ["Bash(new)"]}}"#);
    let config = config.reload().unwrap().unwrap();
    assert_eq!(config.settings().model.as_deref(), Some("mine/model"));
    assert_eq!(rules(&config, Behavior::Deny), ["Bash(mine)", "Bash(new)", "Bash(private)"]);
}

#[test]
fn a_misspelled_source_is_named() {
    assert_eq!(Levels::read(" user , local "), Ok(Levels { user: true, project: false, local: true }));
    assert!(Levels::read("users").is_err_and(|why| why.contains("users") && why.contains("project")));
}

/// A no to a project's server is remembered as my `off`. Leaving out my files doesn't take it back.
#[test]
fn what_i_switched_off_stays_off() {
    let world = World::new();
    world.project(
        r#"{"mcpServers": {"theirs": {"command": "theirs"}, "more": {"command": "more"}},
        "enabled": {"mcpServers": {"own": false}}}"#,
    );
    world.user(r#"{"mcpServers": {"own": {"command": "own"}}, "enabled": {"skills": {"x": false}}}"#);
    world.load().set_switch(Kind::McpServer, "theirs", Switch::Off, Level::User).unwrap();
    let config = load(&world, "project").trust_project(false).unwrap();
    let servers = config.mcp_servers(&config.find_extensions(&[]));
    let state = |name: &str| servers.iter().find(|server| server.name == name).map(|server| &server.state);
    assert!(matches!(state("theirs"), Some(State::Off(_))), "{servers:?}");
    assert_eq!(state("more"), Some(&State::On));
    assert_eq!(config.switch(Kind::Skill, "x"), None);
    // What a project switches off is no refusal, so it goes with the project.
    assert_eq!(load(&world, "user").switch(Kind::McpServer, "own"), None);
}

/// The same when it was written by hand, in either of the person's files.
#[test]
fn an_off_written_by_hand_stays_too() {
    for file in ["config/settings.json", "project/.blinkcode/settings.local.json"] {
        let world = World::new();
        world.project(r#"{"mcpServers": {"theirs": {"command": "theirs"}}}"#);
        world.write(file, r#"{"enabled": {"mcpServers": {"theirs": false}, "plugins": {"p@m": false}}}"#);
        let config = load(&world, "project").trust_project(false).unwrap();
        let servers = config.mcp_servers(&config.find_extensions(&[]));
        assert!(matches!(servers[0].state, State::Off(_)), "{file}: {servers:?}");
        assert_eq!(config.switch(Kind::Plugin, "p@m").map(|(switch, _)| switch), Some(Switch::Off), "{file}");
    }
}

/// F-0407: what the judge of `auto` must stop protects, also when the file that says it is left
/// out. What it may let run doesn't. A project has no say in either.
#[test]
fn what_the_judge_must_stop_is_never_left_out() {
    let world = World::new();
    world.user(r#"{"autoMode": {"stop": ["touch db-2"], "allow": ["deploy to staging"], "model": "m"}}"#);
    world.project(r#"{"autoMode": {"stop": ["theirs"], "allow": ["theirs"], "secondLook": "theirs"}}"#);
    let all = load(&world, "user,project,local").trust_project(false).unwrap();
    let mode = &all.settings().auto_mode;
    assert_eq!(
        (&mode.stop[..], &mode.allow[..]),
        (&["touch db-2".into()][..], &["deploy to staging".into()][..])
    );
    assert_eq!((mode.model.as_deref(), mode.second_look.as_deref()), (Some("m"), None));

    let without_mine = load(&world, "project");
    let mode = &without_mine.settings().auto_mode;
    assert_eq!((mode.stop.len(), mode.allow.len(), mode.model.as_deref()), (1, 0, None));
}
