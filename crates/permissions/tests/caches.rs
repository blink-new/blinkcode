//! Commands that a person would call needless to ask about: caches that a tool fills again, and
//! programs that are there already.
#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "a test may panic")]

mod common;

use std::{fs, os::unix::fs::symlink, process::Command};

use blinkcode_config::Behavior;
use blinkcode_permissions::{Action, Action::*, RuleSet};
use blinkcode_protocol::PermissionMode::{self, AcceptEdits, Auto, Default, Plan};
use common::World;

fn git(world: &World, args: &[&str]) {
    let mut command = Command::new("git");
    command.args(["-c", "user.name=a", "-c", "user.email=a@example.com"]).args(args);
    command.current_dir(&world.root).env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1");
    let done = command.output().unwrap();
    assert!(done.status.success(), "{args:?}: {}", String::from_utf8_lossy(&done.stderr));
}

/// A project of its own with a real repository, whose lists ignore `ignored`.
fn project(ignored: &str) -> World {
    let world = World::new();
    fs::remove_dir_all(world.root.join(".git")).unwrap();
    git(&world, &["init", "-q"]);
    put(&world, ".gitignore", ignored);
    world
}

fn put(world: &World, name: &str, text: &str) {
    let path = world.root.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn said(world: &World, mode: PermissionMode, line: &str) -> Action {
    world.run(&world.engine(RuleSet::new(), true), mode, line).action
}

#[test]
fn a_cache_that_git_ignores_goes_without_a_question() {
    let world = project("dist/\n/target\n__pycache__\nnode_modules\n");
    for folder in ["dist", "target", "src/__pycache__", "web/node_modules", "build", "secret"] {
        put(&world, &format!("{folder}/x"), "x");
    }
    // pytest and uv write a list of their own.
    put(&world, ".venv/.gitignore", "*\n");
    put(&world, ".pytest_cache/.gitignore", "# Created by pytest automatically.\n*\n");
    // A file whose name holds the word that stands for a split index.
    put(&world, "docs/hyperlink", "x");
    git(&world, &["add", "docs/hyperlink", "src/main.rs"]);
    for line in [
        "rm -rf dist",
        "rm -rf ./dist/ target",
        "rm -fr src/__pycache__ .pytest_cache",
        "rm -rf .venv && python3 -m pytest -q",
        "cd web && rm -rf node_modules",
        "rm -rf ROOT/dist",
        "rm -rf \"$(pwd)/dist\"",
        "find . -name x; rm -rf web/node_modules",
    ] {
        for mode in [Default, AcceptEdits, Auto] {
            assert_eq!(said(&world, mode, &world.fill(line)), Allow, "{mode:?}: {line}");
        }
        assert_eq!(said(&world, Plan, &world.fill(line)), Deny, "{line}");
    }
    for line in [
        // Not ignored, and not one of those names.
        "rm -rf build",
        "rm -rf secret",
        "rm -rf dist src",
        "rm -rf */node_modules",
        "rm -rf $X/dist",
        "cd $X && rm -rf dist",
        "find . -name dist -exec rm -rf {} +",
        "sudo rm -rf dist",
        "rm -rf dist; git push",
        "rm -rf ../dist",
    ] {
        assert_eq!(said(&world, AcceptEdits, line), Ask, "{line}");
    }
    // A rule of the person still counts.
    let refuses = RuleSet::new().with(Behavior::Deny, "Edit(dist/**)");
    assert_eq!(world.run(&world.engine(refuses, true), AcceptEdits, "rm -rf dist").action, Deny);
    // Without the sandbox it is a question, as for each command that changes something.
    assert_eq!(world.run(&world.engine(RuleSet::new(), false), Default, "rm -rf dist").action, Ask);
}

#[test]
fn a_cache_with_work_in_it_is_a_question() {
    let asks = |world: &World, line: &str| said(world, AcceptEdits, line) == Ask;

    // A tracked file in an ignored folder, in each form of the index that Git writes.
    for form in [&["update-index", "--index-version", "2"][..], &["update-index", "--index-version", "4"]] {
        let world = project("dist\npackages/a/dist\n");
        put(&world, "dist/x", "x");
        put(&world, "packages/a/dist/kept.js", "x");
        put(&world, "dis.txt", "x");
        git(&world, &["add", "-f", "dis.txt", "packages/a/dist/kept.js"]);
        git(&world, form);
        assert!(asks(&world, "rm -rf packages/a/dist"), "{form:?}");
        // The names of version 4 are shortened, so nothing is known there.
        assert_eq!(asks(&world, "rm -rf dist"), form[2] == "4", "{form:?}");
        git(&world, &["add", "-f", "dist/x"]);
        assert!(asks(&world, "rm -rf dist"), "{form:?}");
    }
    let world = project("dist\n");
    put(&world, "dist/x", "x");
    git(&world, &["add", "-f", "dist/x"]);
    git(&world, &["update-index", "--split-index"]);
    assert!(asks(&world, "rm -rf dist"), "a split index");

    // Taken out of the list again, by a line below or by a list that is nearer.
    let world = project("dist\n!dist\nbuild\n");
    put(&world, "dist/x", "x");
    put(&world, "web/build/x", "x");
    put(&world, "web/.gitignore", "!build\n");
    assert!(asks(&world, "rm -rf dist") && asks(&world, "rm -rf web/build"));

    // A repository of its own, such as a branch for pages.
    let world = project("dist\n");
    put(&world, "dist/.git", "gitdir: ../.git/worktrees/dist\n");
    assert!(asks(&world, "rm -rf dist"));

    // Links, on the way there too, and a project without Git.
    let world = project("dist\ntarget\n");
    put(&world, "other/dist/x", "x");
    symlink(world.root.join("other"), world.root.join("link")).unwrap();
    symlink(&world.out, world.root.join("target")).unwrap();
    assert!(asks(&world, "rm -rf link/dist") && asks(&world, "cd link && rm -rf dist"));
    assert!(asks(&world, "rm -rf target/") && asks(&world, "rm -rf target"));
    assert_eq!(said(&world, AcceptEdits, "rm -rf other/dist"), Allow);
    fs::remove_dir_all(world.root.join(".git")).unwrap();
    // These tests lie in a folder that the repository around them ignores as a whole.
    assert!(asks(&world, "rm -rf other/dist"), "nobody says what is ignored");
}

/// `npx` runs what is installed in the project without a network.
#[test]
fn a_program_of_the_project_starts_in_the_sandbox() {
    let world = World::new();
    put(&world, "node_modules/.bin/eslint", "x");
    put(&world, "web/package.json", "{}");
    for line in ["npx eslint src", "npx -y eslint .", "npm exec -- eslint .", "cd web && npx eslint ."] {
        assert_eq!(said(&world, Default, line), Allow, "{line}");
    }
    for line in ["npx prettier .", "npx eslint@9 .", "npx ../eslint", "npx $X", "cd $X && npx eslint ."] {
        assert_eq!(said(&world, Default, line), Ask, "{line}");
    }
}
