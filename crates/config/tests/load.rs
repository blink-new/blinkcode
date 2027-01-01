//! The limits of `docs/performance.md` that this crate must hold.
//! `cargo nextest run -p blinkcode-config --cargo-profile limits --run-ignored only -E 'binary(load)' --no-capture`
#![allow(clippy::unwrap_used, clippy::print_stdout)]

mod common;

use std::{
    hint::black_box,
    time::{Duration, Instant},
};

use blinkcode_config::{Config, Instructions};
use common::{World, brought};

/// The middle one of many runs, so that a busy moment of the machine doesn't decide.
fn typical(what: &str, limit: Duration, mut run: impl FnMut()) {
    run();
    let mut times: Vec<Duration> = (0..101)
        .map(|_| {
            let start = Instant::now();
            run();
            start.elapsed()
        })
        .collect();
    times.sort();
    println!("{what}: {:?} (slowest {:?}, limit {limit:?})", times[50], times[100]);
    assert!(times[50] < limit, "{what} takes {:?}, the limit is {limit:?}", times[50]);
}

/// Settings at three levels, a dozen instruction files and 25 skills and agents.
fn normal_project() -> World {
    let world = World::new();
    let rules: Vec<String> = (0..40).map(|index| format!("\"Bash(tool{index} run:*)\"")).collect();
    let settings = format!(
        "{{\n// mine\n\"permissions\": {{\"allow\": [{}], \"deny\": [\"Read(.env)\"]}}, \"env\": {{\"A\": \"b\"}}}}",
        rules.join(",\n")
    );
    world.user(&settings).project(&settings).local(&settings);
    world.write("home/.claude/settings.json", &settings);
    world.write(
        "project/.mcp.json",
        r#"{"mcpServers": {"a": {"command": "x"}, "b": {"url": "https://example.com"}}}"#,
    );
    world.write("config/AGENTS.md", "Be brief.\n".repeat(50));
    world.write("project/AGENTS.md", format!("{}\n@docs/style.md\n", "Use tabs.\n".repeat(400)));
    world.write("project/docs/style.md", "Short names.\n".repeat(200));
    for index in 0..8 {
        let rule = format!("---\npaths: src/{index}/**/*.ts\n---\n{}", "Rule.\n".repeat(100));
        world.write(&format!("project/.claude/rules/r{index}.md"), rule);
    }
    skills(&world, 20);
    for index in 0..5 {
        let agent = format!("---\ndescription: agent {index}\ntools: Read, Grep\n---\nx");
        world.write(&format!("project/.claude/agents/a{index}.md"), agent);
    }
    world
}

fn skills(world: &World, count: usize) {
    for index in 0..count {
        let text = format!(
            "---\nname: s{index}\ndescription: does thing {index} for the project\n---\n{}",
            "A line of the skill.\n".repeat(300)
        );
        world.write(&format!("project/.claude/skills/s{index}/SKILL.md"), text);
    }
}

/// Everything a start reads: settings, policy, trust, instructions, notes, skills, agents.
#[test]
#[ignore = "a limit; needs the optimised build"]
fn a_normal_project_loads_in_5_ms() {
    let world = normal_project();
    world.trusted();
    let options = world.options();
    typical("settings, policy and trust", Duration::from_millis(5), || {
        black_box(Config::load(options.clone()).unwrap());
    });
    typical("a whole normal project", Duration::from_millis(5), || {
        let config = Config::load(options.clone()).unwrap();
        black_box(Instructions::load(&config, &|_| false).prompt());
        black_box(config.memory_prompt());
        assert_eq!(brought(&config.find_extensions(&[])).len(), 20);
    });
}

/// The first frame needs the settings only, so 2,000 skills don't touch it. Finding them stays
/// below what a person notices.
#[test]
#[ignore = "a limit; needs the optimised build"]
fn two_thousand_skills_do_not_hold_up_the_start() {
    let world = normal_project();
    skills(&world, 2000);
    world.trusted();
    let options = world.options();
    typical("settings with 2,000 skills there", Duration::from_millis(5), || {
        black_box(Config::load(options.clone()).unwrap());
    });
    let config = Config::load(options).unwrap();
    typical("finding 2,000 skills", Duration::from_millis(60), || {
        assert_eq!(brought(&config.find_extensions(&[])).len(), 2000);
    });
}

/// What happens before every model call when nothing changed.
#[test]
#[ignore = "a limit; needs the optimised build"]
fn looking_for_changes_costs_nothing() {
    let world = normal_project();
    let config = world.trusted();
    let mut instructions = Instructions::load(&config, &|_| false);
    typical("looking for changes", Duration::from_micros(500), || {
        assert!(config.reload().unwrap().is_none());
        assert!(instructions.refresh(&config, &|_| false).is_empty());
    });
}
