//! How deep the path of a rule reaches, what an exception takes out again, and which computers a star stands for:
//! <https://code.claude.com/docs/en/permissions#how-deep-a-pattern-matches>.
#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "a test may panic")]

mod common;

use std::{fs, path::Path, sync::Arc};

use blinkcode_config::{
    Behavior::{self, Allow as Allows, Ask as Asks, Deny as Denies},
    Level, Origin,
};
use blinkcode_permissions::{
    Action::{self, Allow, Ask, Deny},
    Call, PermissionEngine, RuleSet,
};
use blinkcode_protocol::{
    Access,
    PermissionMode::{AcceptEdits, Bypass, Default, DontAsk},
};
use common::World;
use serde_json::Value;

fn put(world: &World, names: &[&str]) {
    for name in names {
        let path = world.root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "x").unwrap();
    }
}

fn edits(engine: &PermissionEngine, path: &Path) -> Action {
    let access = Access::Write { paths: vec![path.to_path_buf()] };
    engine.decide(&Call { tool: "Edit", input: &Value::Null, access: &access, mode: DontAsk }).action
}

fn reads(engine: &PermissionEngine, path: &Path) -> Action {
    let access = Access::Read { paths: vec![path.to_path_buf()] };
    engine.decide(&Call { tool: "Read", input: &Value::Null, access: &access, mode: Bypass }).action
}

/// The table of the page, with its own project.
#[test]
fn each_shape_of_a_path_has_its_depth() {
    let world = World::new();
    put(
        &world,
        &["src/app.ts", "vendor/pkg/src/lib.js", "src/components/a.ts", "vendor/src/components/a.ts"],
    );
    let (top, deep) = (world.root.join("src/app.ts"), world.root.join("vendor/pkg/src/lib.js"));
    for (rule, behavior, at_top, below) in [
        ("Edit(src/**)", Allows, true, false),
        ("Edit(src/**)", Denies, true, true),
        ("Edit(src/**)", Asks, true, true),
        ("Edit(./src/**)", Denies, true, true),
        ("Edit(/src/**)", Allows, true, false),
        ("Edit(/src/**)", Denies, true, false),
        ("Edit(**/src/**)", Allows, true, true),
        ("Edit(**/src/**)", Denies, true, true),
        ("Edit(src)", Denies, true, true),
    ] {
        let engine = |mut rules: RuleSet| {
            rules.add(behavior, rule, Origin::default());
            world.engine(rules, true)
        };
        for (path, fits) in [(&top, at_top), (&deep, below)] {
            let got = match behavior {
                Allows => edits(&engine(RuleSet::new()), path) == Allow,
                // Everything else is allowed, so only this rule can stand in the way.
                _ => edits(&engine(RuleSet::new().with(Allows, "Edit")), path) == Deny,
            };
            assert_eq!(got, fits, "{behavior:?} {rule}: {}", path.display());
        }
    }
    // Two names have one place.
    let engine =
        world.engine(RuleSet::new().with(Denies, "Edit(src/components/**)").with(Allows, "Edit"), true);
    assert_eq!(edits(&engine, &world.root.join("src/components/a.ts")), Deny);
    assert_eq!(edits(&engine, &world.root.join("vendor/src/components/a.ts")), Allow);
}

/// A nested folder is refused to a command as well, and the sandbox hears of it.
#[test]
fn a_nested_folder_is_closed_to_commands() {
    let world = World::new();
    put(&world, &["secrets/a.txt", "pkg/secrets/b.txt", "pkg/open/c.txt"]);
    let engine = Arc::new(world.engine(RuleSet::new().with(Denies, "Read(secrets/**)"), true));
    for mode in [Default, AcceptEdits, Bypass] {
        for line in ["cat secrets/a.txt", "cat pkg/secrets/b.txt", "cd pkg && cat secrets/b.txt"] {
            assert_eq!(world.run(&engine, mode, line).action, Deny, "{mode:?} {line}");
        }
        assert_eq!(world.run(&engine, mode, "cat pkg/open/c.txt").action, Allow);
    }
    let hidden = engine.refused_files().files;
    for name in ["secrets", "pkg/secrets"] {
        assert!(hidden.iter().any(|file| file.starts_with(world.root.join(name))), "{name}: {hidden:?}");
    }
    assert!(engine.passes_over(&world.root, true)(&world.root.join("pkg/secrets/b.txt")));
    assert!(engine.refuses_reading(&world.root.join("pkg/secrets/b.txt")));
    // `..` leads to one folder, and to no other one of that name.
    let engine = world.engine(RuleSet::new().with(Denies, "Read(../out/**)"), true);
    put(&world, &["pkg/out/x.txt"]);
    assert_eq!(reads(&engine, &world.root.join("pkg/out/x.txt")), Allow);
}

/// An exception works as in a `.gitignore`.
#[test]
fn what_an_exception_takes_out_again() {
    let world = World::new();
    let all =
        ["a.env", "sub/sample.env", "secrets/open.txt", "secrets/public/a.txt", "docs/a.md", "src/main.rs"];
    put(&world, &all);
    fs::create_dir_all(world.home.join("notes/public")).unwrap();
    fs::write(world.home.join("notes/public/a.txt"), "x").unwrap();
    for (rules, path, wanted) in [
        (&["Read(*.env)", "Read(!sample.env)"][..], "sub/sample.env", Allow),
        (&["Read(*.env)", "Read(!sample.env)"], "a.env", Deny),
        (&["Read(!sample.env)", "Read(*.env)"], "sub/sample.env", Deny),
        // The folder `secrets/public` is refused itself.
        (&["Read(secrets/**)", "Read(!secrets/public/**)"], "secrets/public/a.txt", Deny),
        (&["Read(secrets/*)", "Read(!secrets/public/**)"], "secrets/public/a.txt", Deny),
        (&["Read(secrets)", "Read(!secrets/open.txt)"], "secrets/open.txt", Deny),
        (&["Read(**)", "Read(!src/**)"], "src/main.rs", Deny),
        // Here it isn't any more, or never was.
        (&["Read(secrets/**)", "Read(!secrets/public)"], "secrets/public/a.txt", Allow),
        (&["Read(secrets/**)", "Read(!secrets/open.txt)"], "secrets/open.txt", Allow),
        // No exception reaches a rule that begins with `/`.
        (&["Read(/docs/**)", "Read(!docs/a.md)"], "docs/a.md", Deny),
        (&["Read(./docs/**)", "Read(!docs/a.md)"], "docs/a.md", Allow),
    ] {
        let set = rules.iter().fold(RuleSet::new(), |set, rule| set.with(Denies, rule));
        assert!(set.problems().is_empty(), "{rules:?}: {:?}", set.problems());
        let engine = world.engine(set, true);
        let path = world.root.join(path);
        assert_eq!(reads(&engine, &path), wanted, "{rules:?} {}", path.display());
        let line = format!("cat '{}'", path.display());
        assert_eq!(world.run(&engine, Bypass, &line).action, wanted, "{rules:?} {line}");
    }
    let set = RuleSet::new().with(Denies, "Read(~/notes/**)").with(Denies, "Read(!~/notes/public/**)");
    assert!(set.problems()[0].message.contains("takes nothing out"), "{:?}", set.problems());
    assert_eq!(reads(&world.engine(set, true), &world.home.join("notes/public/a.txt")), Deny);
    // Another file of settings takes nothing out of this one.
    let mut set = RuleSet::new();
    let of = |file: &str| Origin { level: Level::User, file: world.home.join(file), ..Origin::default() };
    set.add(Denies, "Read(*.env)", of("a.json"));
    set.add(Denies, "Read(!sample.env)", of("b.json"));
    assert_eq!(reads(&world.engine(set, true), &world.root.join("sub/sample.env")), Deny);
}

/// Under `allow` an exception makes a permission smaller, and nothing may make it larger again.
#[test]
fn an_exception_of_a_permission_always_takes_out() {
    let world = World::new();
    put(&world, &["src/a.rs", "src/gen/b.rs"]);
    fs::create_dir_all(world.home.join("notes/public")).unwrap();
    for (rules, allowed, kept) in [
        (["Edit(src/**)", "Edit(!src/gen/**)"], "ROOT/src/a.rs", "ROOT/src/gen/b.rs"),
        (["Edit(/src/**)", "Edit(!src/gen/**)"], "ROOT/src/a.rs", "ROOT/src/gen/b.rs"),
        (["Edit(src/**)", "Edit(!/src/gen/**)"], "ROOT/src/a.rs", "ROOT/src/gen/b.rs"),
        (["Edit(~/notes/**)", "Edit(!~/notes/public/**)"], "HOME/notes/a.md", "HOME/notes/public/b.md"),
    ] {
        let set = rules.iter().fold(RuleSet::new(), |set, rule| set.with(Allows, rule));
        assert!(set.problems().is_empty(), "{rules:?}: {:?}", set.problems());
        let engine = world.engine(set, true);
        assert_eq!(edits(&engine, Path::new(&world.fill(allowed))), Allow, "{rules:?} {allowed}");
        assert_eq!(edits(&engine, Path::new(&world.fill(kept))), Deny, "{rules:?} {kept}");
    }
}

/// On a Mac `/etc` is a link to `/private/etc`. Who refuses the one means the files.
#[test]
fn a_refusal_through_a_link_holds_at_the_real_place() {
    let world = World::new();
    fs::create_dir_all(world.home.join("real/deep")).unwrap();
    for name in ["real/x", "real/deep/y"] {
        fs::write(world.home.join(name), "x").unwrap();
    }
    std::os::unix::fs::symlink(world.home.join("real"), world.home.join("lnk")).unwrap();
    let whole = format!("Read(/{}/lnk/**)", world.home.display());
    for rule in ["Read(~/lnk/**)", "Read(~/lnk/deep/**)", &whole] {
        for behavior in [Denies, Asks] {
            let engine = world.engine(RuleSet::new().with(behavior, rule), false);
            let wanted = if behavior == Denies { Deny } else { Ask };
            for path in ["real/deep/y", "lnk/deep/y"] {
                let path = world.home.join(path);
                assert_eq!(reads(&engine, &path), wanted, "{rule}: {}", path.display());
                let line = format!("cat '{}'", path.display());
                assert_eq!(world.run(&engine, Bypass, &line).action, wanted, "{rule}: {line}");
            }
        }
    }
    // A permission through a link is for the files that it names, and they lie elsewhere.
    let engine = world.engine(RuleSet::new().with(Allows, "Read(~/lnk/**)"), false);
    assert_eq!(world.run(&engine, Default, "cat ~/real/x").action, Ask);
}

/// A star in the name of a computer stands for letters between two dots, and only at the start for any number of names.
#[test]
fn a_star_in_a_host_crosses_no_dot() {
    let world = World::new();
    let fetches = |behavior: Behavior, rule: &str, host: &str| {
        let engine = world.engine(RuleSet::new().with(behavior, rule), true);
        let access = Access::Network { url: format!("https://{host}/x") };
        engine.decide(&Call { tool: "WebFetch", input: &Value::Null, access: &access, mode: Default }).action
    };
    for (rule, host, fits) in [
        ("WebFetch(domain:example.com)", "example.com", true),
        ("WebFetch(domain:example.com)", "EXAMPLE.com.", true),
        ("WebFetch(domain:example.com)", "api.example.com", false),
        ("WebFetch(domain:*.example.com)", "api.example.com", true),
        ("WebFetch(domain:*.example.com)", "a.b.example.com", true),
        ("WebFetch(domain:*.example.com)", "example.com", false),
        ("WebFetch(domain:*.example.com)", "badexample.com", false),
        ("WebFetch(domain:example.*)", "example.org", true),
        ("WebFetch(domain:example.*)", "example.evil.com", false),
        ("WebFetch(domain:api.*.com)", "api.a.com", true),
        ("WebFetch(domain:api.*.com)", "api.a.evil.com", false),
        ("WebFetch(domain:*)", "a.b.c.d", true),
        ("WebFetch(domain:*example.com)", "badexample.com", true),
        ("WebFetch(domain:*example.com)", "evil.example.com", false),
    ] {
        assert_eq!(fetches(Allows, rule, host) == Allow, fits, "{rule} {host}");
        assert!(!fits || fetches(Denies, rule, host) == Deny, "{rule} {host}");
    }
    // Who refuses more than one means every one of them.
    assert_eq!(fetches(Denies, "WebFetch(domain:example.*)", "example.co.uk"), Deny);
}
