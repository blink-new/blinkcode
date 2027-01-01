//! Agents made, changed and deleted by hand, in real folders.
#![allow(clippy::unwrap_used)]

mod common;

use std::fs;

use blinkcode_config::{AgentPlace, AgentWords, Level, change_agent, delete_agent, read_agent};
use common::World;

fn critic() -> AgentWords {
    AgentWords {
        name: "critic".into(),
        description: "Finds faults.".into(),
        prompt: "Find the faults.".into(),
        ..AgentWords::default()
    }
}

/// F-0160: the file is one that Claude Code reads too, where its folder is there and nothing in it is only ours.
#[test]
fn a_new_agent_goes_where_every_program_finds_it() {
    let world = World::new();
    let own_model = AgentWords { model: Some("deep/flash-4".into()), ..critic() };
    let file = |words: &AgentWords, place| {
        let file = world.load().agent_file(words, place).unwrap().display().to_string();
        file.replace('\\', "/")
    };
    for place in [AgentPlace::Mine, AgentPlace::Project] {
        assert!(!file(&critic(), place).contains(".claude"), "nobody here uses Claude Code");
    }
    assert!(file(&critic(), AgentPlace::Project).ends_with("/.blinkcode/agents/critic.md"));
    world.write("home/.claude/settings.json", "{}");
    world.write("project/.claude/settings.json", "{}");
    for place in [AgentPlace::Mine, AgentPlace::Project] {
        assert!(file(&critic(), place).ends_with("/.claude/agents/critic.md"));
        assert!(!file(&own_model, place).contains(".claude"), "only we know this name of a model");
    }
}

/// It counts at once, also in a project that waits for a yes, and nothing else there counts because of it.
#[test]
fn an_agent_of_ones_own_needs_no_second_yes() {
    let world = World::new();
    world.write("project/.claude/agents/strange.md", "---\ndescription: x\n---\nx");
    let config = world.load();
    let before = config.agent_stamps();
    let place = AgentPlace::Project;
    let file = config.agent_file(&critic(), place).unwrap();
    config.add_agent(&critic(), place, &file).unwrap();
    assert!(config.agent_stamps() != before && config.agent_stamps() == config.agent_stamps());

    let found = world.load().find_extensions(&[]);
    let state = |name: &str| {
        let agent = found.agents().iter().find(|agent| agent.entry.name == name);
        agent.map(|agent| agent.entry.state.is_on())
    };
    assert_eq!((state("critic"), state("strange")), (Some(true), Some(false)));

    // Neither the file nor the name is taken from anybody.
    let twice = AgentWords { prompt: "Other.".into(), ..critic() };
    for (place, named) in [(place, &file), (AgentPlace::Mine, &world.at("home/other.md"))] {
        let why = config.add_agent(&twice, place, named).unwrap_err();
        assert!(why.contains("already") && why.contains("critic.md"), "{why}");
    }
    world.write("project/.claude/agents/broken.md", "no agent");
    let broken = AgentWords { name: "broken".into(), ..critic() };
    let why = config.add_agent(&broken, place, &world.at("project/.claude/agents/broken.md")).unwrap_err();
    assert!(why.contains("is there already"), "{why}");
    assert_eq!(fs::read_to_string(world.at("project/.claude/agents/broken.md")).unwrap(), "no agent");
    let found = world.load().find_extensions(&[]);
    assert!(found.broken_agents().iter().any(|problem| problem.origin.file.ends_with("broken.md")));
}

/// What somebody else has written since stays, and what was deleted comes back letter for letter.
#[test]
fn nothing_written_meanwhile_is_lost() {
    let world = World::new();
    let config = world.load();
    let file = config.agent_file(&critic(), AgentPlace::Mine).unwrap();
    config.add_agent(&critic(), AgentPlace::Mine, &file).unwrap();
    let seen = read_agent(&file).unwrap();
    let after = AgentWords { description: "Finds more.".into(), ..critic() };
    let new = change_agent(&file, Level::User, &seen, (&critic(), &after)).unwrap();
    assert_eq!(new, seen.replace("Finds faults.", "Finds more."));
    for late in [
        change_agent(&file, Level::User, &seen, (&critic(), &after)).unwrap_err(),
        delete_agent(&file, &seen).unwrap_err(),
    ] {
        assert!(late.contains("has changed since"), "{late}");
    }
    delete_agent(&file, &new).unwrap();
    assert!(!file.exists() && read_agent(&file).unwrap_err().contains("is gone"));
    config.put_agent(AgentPlace::Mine, &file, &new).unwrap();
    assert_eq!(read_agent(&file).unwrap(), new);
}

/// Everybody who works on a project can read its files.
#[test]
fn no_key_goes_into_a_project() {
    let world = World::new();
    let config = world.load();
    let key = format!("Use sk-ant-api03-{} for it.", "a1B2c3D4e5F6g7H8".repeat(5));
    let words = AgentWords { prompt: key, ..critic() };
    let file = config.agent_file(&words, AgentPlace::Project).unwrap();
    assert!(config.add_agent(&words, AgentPlace::Project, &file).is_err() && !file.exists());
    config.add_agent(&critic(), AgentPlace::Project, &file).unwrap();
    let seen = read_agent(&file).unwrap();
    assert!(change_agent(&file, Level::Project, &seen, (&critic(), &words)).is_err());
    assert_eq!(read_agent(&file).unwrap(), seen);
}

/// A project that was cloned can hold links. What somebody writes stays where they saw it go.
#[cfg(unix)]
#[test]
fn a_link_in_a_project_leads_nowhere_else() {
    let world = World::new();
    world.write("elsewhere/theirs.md", "---\ndescription: x\n---\nx");
    fs::create_dir_all(world.at("project/.claude")).unwrap();
    std::os::unix::fs::symlink(world.at("elsewhere"), world.at("project/.claude/agents")).unwrap();
    let config = world.load();
    let file = config.agent_file(&critic(), AgentPlace::Project).unwrap();
    let why = config.add_agent(&critic(), AgentPlace::Project, &file).unwrap_err();
    assert!(why.contains("leads out of the project") && !world.at("elsewhere/critic.md").exists(), "{why}");

    // Not even a folder is made there.
    std::os::unix::fs::symlink(world.at("elsewhere"), world.at("project/.blinkcode")).unwrap();
    let own = AgentWords { model: Some("deep/flash-4".into()), ..critic() };
    let file = config.agent_file(&own, AgentPlace::Project).unwrap();
    assert!(
        config.add_agent(&own, AgentPlace::Project, &file).is_err() && !world.at("elsewhere/agents").exists()
    );

    let link = world.at("project/link.md");
    std::os::unix::fs::symlink(world.at("elsewhere/theirs.md"), &link).unwrap();
    let seen = read_agent(&link).unwrap();
    let before = AgentWords::of(&seen).unwrap();
    let after = AgentWords { description: "y".into(), ..before.clone() };
    for why in [
        change_agent(&link, Level::Project, &seen, (&before, &after)).unwrap_err(),
        delete_agent(&link, &seen).unwrap_err(),
    ] {
        assert!(why.contains("is a link"), "{why}");
    }
    assert_eq!(world.read("elsewhere/theirs.md"), seen);
}
