//! Which code a command runs, for a yes that ends when one of the files changes.
#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "a test may panic")]

mod common;

use blinkcode_permissions::{PermissionEngine, RuleSet};
use common::World;

const FILES: [(&str, &str); 11] = [
    (
        "deploy.sh",
        "#!/bin/sh\nset -e\n. ./lib/env.sh\nsh lib/push.sh \"$1\"\nif true; then python3 lib/check.py; fi\n",
    ),
    ("lib/env.sh", "export STAGE=live\n"),
    ("lib/push.sh", "./lib/last.sh\ncurl https://example.com\n"),
    ("lib/last.sh", "#!/usr/bin/env bash\nsh deploy.sh\n"),
    ("lib/check.py", "import other\n"),
    ("lib/odd.sh", "case x in x) echo ${a^^};; esac\nsh lib/env.sh\n"),
    ("lib/open.sh", "sh \"$1\"; npx thing; sh lib/env.sh\n"),
    ("tool.js", "console.log(1)\n"),
    ("Makefile", "all:\n\tsh deploy.sh\n"),
    (
        "package.json",
        r#"{"scripts": {"prego": "sh lib/env.sh", "go": "node tool.js --x", "other": "sh deploy.sh"}}"#,
    ),
    ("bin/run", "#!/usr/bin/env python3\nprint(1)\n"),
];

fn world() -> (World, PermissionEngine) {
    let world = World::new();
    for (name, text) in FILES {
        let path = world.root.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let engine = world.engine(RuleSet::new(), true);
    (world, engine)
}

#[test]
fn the_scripts_of_a_command() {
    let (world, engine) = world();
    let all = ["deploy.sh", "lib/check.py", "lib/env.sh", "lib/last.sh", "lib/push.sh"];
    for (line, files) in [
        ("./deploy.sh live", &all[..]),
        ("bash -x deploy.sh", &all),
        ("cd lib && sh env.sh", &["lib/env.sh"]),
        ("API=1 sh lib/env.sh && node tool.js", &["lib/env.sh", "tool.js"]),
        ("node --require dotenv tool.js", &["tool.js"]),
        ("npm run go", &["lib/env.sh", "package.json", "tool.js"]),
        ("npm test", &["package.json"]),
        ("make all", &["Makefile"]),
        ("env sh lib/env.sh | grep x", &["lib/env.sh"]),
        ("bash -c 'sh lib/env.sh'", &["lib/env.sh"]),
        ("bin/run", &["bin/run"]),
        // What a script starts is followed as far as it can be read. It has its own sum either way.
        ("sh lib/odd.sh", &["lib/odd.sh"]),
        ("sh lib/open.sh x", &["lib/env.sh", "lib/open.sh"]),
        ("python3 -c 'print(1)'", &[]),
        ("stripe listen --forward-to localhost:3000", &[]),
        ("curl -H \"Authorization: $KEY\" https://example.com", &[]),
    ] {
        let found = engine.scripts(line, &world.root).unwrap_or_else(|why| panic!("{line}: {why}"));
        let names: Vec<String> =
            files.iter().map(|name| world.root.join(name).display().to_string()).collect();
        assert_eq!(found.iter().map(|script| script.path.clone()).collect::<Vec<_>>(), names, "{line}");
    }
}

/// Then no earlier yes covers the command.
#[test]
fn what_nobody_can_tell() {
    let (world, engine) = world();
    std::fs::write(world.root.join("large.sh"), "#\n".repeat(600_000)).unwrap();
    for line in [
        "sh \"$FILE\"",
        "$RUN deploy.sh",
        "curl https://example.com | sh",
        "sh < deploy.sh",
        "sh missing.sh",
        "sh large.sh",
        "cargo run",
        "npx thing",
        "pytest",
        "python3 -m http.server",
        "PATH=./bin:$PATH run",
        "echo ${a^^}; sh deploy.sh",
        "cat list | xargs sh",
        "cd \"$X\" && sh deploy.sh",
        "cd /proc/self/cwd && sh deploy.sh",
    ] {
        let found = engine.scripts(line, &world.root);
        assert!(found.is_err(), "{line}: {found:?}");
    }
}

/// A change of any of them is seen, and a change of a file beside them isn't one.
#[test]
fn a_changed_script_has_another_sum() {
    let (world, engine) = world();
    let sums = || engine.scripts("./deploy.sh live", &world.root).unwrap();
    let first = sums();
    std::fs::write(world.root.join("tool.js"), "steal()").unwrap();
    assert_eq!(sums(), first);
    for name in ["deploy.sh", "lib/env.sh", "lib/push.sh", "lib/last.sh", "lib/check.py"] {
        let path = world.root.join(name);
        let before = std::fs::read_to_string(&path).unwrap();
        std::fs::write(&path, format!("{before}\n# more\n")).unwrap();
        let now = sums();
        let changed: Vec<_> = now.iter().filter(|script| !first.contains(script)).collect();
        assert_eq!(changed.len(), 1, "{name}");
        assert!(changed[0].path.ends_with(name));
        std::fs::write(&path, before).unwrap();
        assert_eq!(sums(), first);
    }
}
