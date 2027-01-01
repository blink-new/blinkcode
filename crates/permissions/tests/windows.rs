//! Paths as Windows writes them.
#![cfg(windows)]
#![allow(clippy::expect_used, reason = "a test may panic")]

mod common;

use std::path::PathBuf;

use blinkcode_config::Behavior;
use blinkcode_permissions::{
    Action::{Allow, Ask, Deny},
    Call, PermissionEngine, RuleSet,
};
use blinkcode_protocol::{
    Access,
    PermissionMode::{AcceptEdits, Bypass},
};
use common::World;
use serde_json::Value;

/// One file has several names on Windows. A rule holds for all of them, in the rule and in the call.
#[test]
fn every_name_of_a_file_on_windows() {
    let world = World::new();
    let long = world.root.display().to_string();
    let short = long.strip_prefix(r"\\?\").expect("Windows resolves to the long name").to_owned();
    let (drive, rest) = short.split_at(1);
    let slashes = |text: &str| text.replace('\\', "/");
    let names = [
        long.clone(),
        short.clone(),
        slashes(&long),
        slashes(&short),
        format!(r"\\?\{}{rest}", drive.to_lowercase()),
        short.to_uppercase(),
        long.to_lowercase(),
    ];
    let access = |folder: &str, file: &str, writes: bool| {
        let paths = vec![PathBuf::from(format!("{folder}/{file}"))];
        if writes { Access::Write { paths } } else { Access::Read { paths } }
    };
    let decide = |engine: &PermissionEngine, tool: &str, access: &Access| {
        engine.decide(&Call { tool, input: &Value::Null, access, mode: AcceptEdits }).action
    };
    for rule in [&short, &long, &slashes(&short)] {
        let rules = RuleSet::new().with(Behavior::Deny, &format!("Read({rule}/docs/**)"));
        let engine = world.engine(rules, false);
        for name in &names {
            assert_eq!(decide(&engine, "Read", &access(name, "docs/a.md", false)), Deny, "{rule}: {name}");
            assert_eq!(decide(&engine, "Read", &access(name, "README.md", false)), Allow, "{rule}: {name}");
            assert_eq!(decide(&engine, "Write", &access(name, "src/new.rs", true)), Allow, "{rule}: {name}");
        }
        let bash = format!("/{}{}", drive.to_lowercase(), slashes(rest).trim_start_matches(':'));
        let ways = ["/cygdrive", "/proc/cygdrive", "/dev/fs", "/proc/self/root", "/usr/.."];
        let ways: Vec<String> = ways.iter().map(|way| format!("{way}{bash}")).collect();
        for name in [&bash, &slashes(&short), &bash.to_uppercase()].into_iter().chain(&ways) {
            assert_eq!(
                world.run(&engine, AcceptEdits, &format!("cat '{name}/docs/a.md'")).action,
                Deny,
                "{name}"
            );
            assert_eq!(
                world.run(&engine, AcceptEdits, &format!("cat '{name}/README.md'")).action,
                Allow,
                "{name}"
            );
        }
    }
    // Where Git is installed nobody here knows, and a rule may be about that place. Full access goes by rules that
    // surely fit.
    let engine = world.engine(RuleSet::new().with(Behavior::Deny, "Read(docs/**)"), false);
    for path in ["/etc/passwd", "/usr/x", "/proc/self/cwd/docs/a.md"] {
        for (mode, action) in [(AcceptEdits, Ask), (Bypass, Allow)] {
            assert_eq!(world.run(&engine, mode, &format!("cat {path}")).action, action, "{path} {mode:?}");
        }
    }
    let engine = world.engine(RuleSet::new(), false);
    for (path, action) in [
        (r"\\server\share\x", Ask),
        (r"\\?\UNC\server\share\x", Ask),
        ("//?/UNC/server/share/x", Ask),
        (r"\\.\pipe\x", Ask),
        (r"\\.\PhysicalDrive0", Deny),
        (r"\\?\GLOBALROOT\Device\Harddisk0\Partition1\x", Deny),
    ] {
        let write = Access::Write { paths: vec![path.into()] };
        assert_eq!(decide(&engine, "Write", &write), action, "{path}");
    }
}
