//! What the sandbox puts into a project while a command runs counts as not there.
#![allow(clippy::unwrap_used, reason = "a test may panic")]

mod common;

use std::{fs, path::Path};

use blinkcode_config::{Instructions, ignore_placeholders};
use common::World;

/// Stands for the question the sandbox answers: empty, and with its mark beside the project.
fn is_one(path: &Path) -> bool {
    let is_empty = match fs::read_dir(path) {
        Ok(mut inside) => inside.next().is_none(),
        Err(_) => fs::read(path).is_ok_and(|text| text.is_empty() || text == b"{}\n"),
    };
    is_empty && path.ancestors().any(|folder| folder.join("a-command-runs").exists())
}

const FOLDERS: [&str; 5] =
    [".mcp.json", ".agents", ".claude", ".blinkcode/skills", ".blinkcode/settings.local.json"];
const FILES: [(&str, &str); 2] = [(".blinkcode/settings.json", "{}\n"), (".blinkcode/AGENTS.md", "")];

/// They come and go while the settings, the skills and the instructions are watched. Nobody is told,
/// nothing is read again, and what a person really puts there counts at once.
#[test]
fn what_the_sandbox_puts_there_is_not_there() {
    ignore_placeholders(is_one);
    let world = World::new();
    world.write("project/AGENTS.md", "Use tabs.");
    fs::create_dir_all(world.at("project/.blinkcode")).unwrap();
    let config = world.load();
    let mut instructions = Instructions::load(&config, &|_| false);
    let found = config.find_extensions(&[]);
    let said = |config: &blinkcode_config::Config| {
        (config.problems().to_vec(), config.find_extensions(&[]).problems().to_vec())
    };
    let before = said(&config);

    world.write("a-command-runs", "");
    let at = |name: &str| world.at(&format!("project/{name}"));
    FOLDERS.iter().for_each(|name| fs::create_dir(at(name)).unwrap());
    FILES.iter().for_each(|(name, text)| fs::write(at(name), text).unwrap());
    assert!(config.reload().unwrap().is_none() && found.is_current(), "nothing wakes up");
    assert!(instructions.refresh(&config, &|_| false).is_empty());
    // A session that starts at this moment hears nothing either.
    let fresh = world.load();
    assert_eq!(said(&fresh), before);
    assert_eq!(Instructions::load(&fresh, &|_| false).files().len(), 1);

    // Without the mark the same folder is somebody's mistake, and that is said.
    fs::remove_file(world.at("a-command-runs")).unwrap();
    let new = config.reload().unwrap().expect("now it is there");
    assert!(new.problems().iter().any(|problem| problem.message.contains("it is a folder, not a file")));

    FOLDERS.iter().for_each(|name| fs::remove_dir(at(name)).unwrap());
    FILES.iter().for_each(|(name, _)| fs::remove_file(at(name)).unwrap());
    world.write("a-command-runs", "");
    fs::write(at(".blinkcode/settings.json"), r#"{"permissions": {"deny": ["Bash"]}}"#).unwrap();
    let real = config.reload().unwrap().expect("a real file counts, also while a command runs");
    assert_eq!(real.settings().permissions.deny, ["Bash"]);
}
