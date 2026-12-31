//! An empty folder in the place of a file is nobody's mistake: the sandbox lays some while a command runs.
#![allow(clippy::unwrap_used, reason = "a test may panic")]

mod common;

use std::fs;

use blinkcode_config::{Config, Instructions};
use common::World;

/// What the sandbox covers in a project, and what we read in there.
const PLACES: [&str; 10] = [
    ".mcp.json",
    ".vscode",
    ".agents",
    ".claude",
    "CLAUDE.md",
    ".blinkcode/skills/a/SKILL.md",
    ".blinkcode/rules",
    ".blinkcode/agents",
    ".blinkcode/settings.json",
    ".blinkcode/settings.local.json",
];

/// They come and go while the settings, the skills and the instructions are watched. Nobody is told,
/// nothing is read again, and what a person really puts there counts at once.
#[test]
fn an_empty_folder_is_not_there() {
    let world = World::new();
    world.write("project/AGENTS.md", "Use tabs.");
    fs::create_dir_all(world.at("project/.blinkcode/skills/a")).unwrap();
    let config = world.load();
    let mut instructions = Instructions::load(&config, &|_| false);
    let found = config.find_extensions(&[]);
    let said = |config: &Config| {
        let found = config.find_extensions(&[]);
        let instructions = Instructions::load(config, &|_| false);
        (config.problems().to_vec(), found.problems().to_vec(), instructions.problems())
    };
    let before = said(&config);

    let at = |name: &str| world.at(&format!("project/{name}"));
    PLACES.iter().for_each(|name| fs::create_dir(at(name)).unwrap());
    assert!(config.reload().unwrap().is_none() && found.is_current(), "nothing wakes up");
    assert!(instructions.refresh(&config, &|_| false).is_empty());
    // A session that starts at this moment hears nothing either.
    let fresh = world.load();
    assert_eq!(said(&fresh), before);
    assert_eq!(Instructions::load(&fresh, &|_| false).files().len(), 1);

    // With something in it, it is somebody's mistake, and that is said.
    world.write("project/.mcp.json/servers.json", "{}");
    let new = config.reload().unwrap().expect("now it is there");
    assert!(new.problems().iter().any(|problem| problem.message.contains("it is a folder, not a file")));

    fs::remove_dir(at(".blinkcode/settings.json")).unwrap();
    world.write("project/.blinkcode/settings.json", r#"{"permissions": {"deny": ["Bash"]}}"#);
    let real = new.reload().unwrap().expect("a real file counts at once");
    assert_eq!(real.settings().permissions.deny, ["Bash"]);
}

/// Whatever took the place of the company's rules, it doesn't mean that there are none.
#[test]
fn an_empty_folder_does_not_switch_the_company_off() {
    let world = World::new();
    fs::create_dir_all(world.at("company/managed.json")).unwrap();
    let error = Config::load(world.options()).unwrap_err().to_string();
    assert!(error.contains("it is a folder, not a file"), "{error}");
}
