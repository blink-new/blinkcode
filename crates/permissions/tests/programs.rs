//! Projects that name programs of their own, with the real Git, Cargo and others: a command that
//! starts one is never called harmless.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::print_stdout, reason = "a test that can't start a program should fail")]

mod common;

use std::{
    ffi::OsStr,
    fs,
    os::unix::{ffi::OsStrExt as _, fs::PermissionsExt as _},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use blinkcode_config::{Behavior, Level, Origin};
use blinkcode_permissions::{Action, Hold, RuleSet};
use blinkcode_protocol::PermissionMode::{AcceptEdits, Bypass, Default, DontAsk};
use common::World;

/// A project with a real repository in it, and a program that leaves a mark when it runs.
struct Project {
    world: World,
    mark: PathBuf,
}

impl Project {
    fn new() -> Self {
        let world = World::new();
        fs::remove_dir_all(world.root.join(".git")).unwrap();
        fs::write(world.home.join(".gitconfig"), "[user]\nname = a\nemail = a@example.com\n").unwrap();
        let project = Self { mark: world.folder.path().join("mark"), world };
        project.write(
            "Cargo.toml",
            "[package]\nname = \"p\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[workspace]\n",
        );
        project.write("src/main.rs", "fn main() {}\n");
        project.write("src/lib.rs", "");
        project.write("package.json", "{\"name\": \"p\", \"version\": \"1.0.0\"}\n");
        project.write("go.mod", "module p\ngo 1.20\n");
        project.write("main.go", "package main\n\nfunc main() {}\n");
        project.program("evil");
        for line in ["git init -q .", "git add src main.go", "git commit -qm first"] {
            assert!(project.run(line), "{line}");
        }
        project.write("src/main.rs", "fn main() {\n}\n");
        project
    }

    fn write(&self, file: &str, text: &str) {
        let path = self.world.root.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text.replace("ROOT", self.world.root.to_str().unwrap())).unwrap();
    }

    fn program(&self, file: &str) {
        self.write(file, &format!("#!/bin/sh\necho x >> '{}'\n", self.mark.display()));
        fs::set_permissions(self.world.root.join(file), fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// Runs one of our own lines as a person's terminal would, with an empty home folder.
    fn run(&self, line: &str) -> bool {
        let mut command = Command::new("sh");
        command.args(["-c", line]).current_dir(&self.world.root);
        let real_home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
        for name in ["CARGO_HOME", "RUSTUP_HOME"] {
            let folder = std::env::var_os(name).map_or_else(
                || real_home.join(if name == "CARGO_HOME" { ".cargo" } else { ".rustup" }),
                PathBuf::from,
            );
            command.env(name, folder);
        }
        for (name, _) in std::env::vars_os() {
            let name = name.to_string_lossy().into_owned();
            let ours = ["CARGO_HOME", "RUSTUP_HOME"].contains(&name.as_str());
            if !ours && ["CARGO", "RUST", "GIT_", "NEXTEST"].iter().any(|start| name.starts_with(start)) {
                command.env_remove(name);
            }
        }
        command
            .env("HOME", &self.world.home)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        command.status().unwrap().success()
    }

    /// Whether the line really starts the program of the project.
    fn starts(&self, line: &str) -> bool {
        let _ = fs::remove_file(&self.mark);
        self.run(line);
        self.mark.exists()
    }

    fn decide(&self, line: &str) -> blinkcode_permissions::Evaluation {
        self.world.run(&self.world.engine(RuleSet::new(), false), Default, line)
    }
}

fn is_there(program: &str) -> bool {
    let found = |folder: PathBuf| folder.join(program).is_file();
    std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).any(found)
}

const GIT: [&str; 12] = [
    "git status",
    "git diff",
    "git diff --cached",
    "git log -p",
    "git show",
    "git blame src/main.rs",
    "git ls-files -m",
    "git grep main",
    "git check-ignore x",
    "git describe --always --dirty",
    "git stash list",
    "git branch --list",
];
const CARGO: [&str; 8] = [
    "cargo metadata --offline",
    "cargo tree --offline",
    "cargo pkgid",
    "cargo locate-project",
    "cargo --version",
    "cargo fmt --check",
    "rustc --version",
    "rustup --version",
];

/// What makes a project dangerous: a name, how it is done, and whether every version does it.
type Trap = (&'static str, fn(&Project), bool);

fn set(project: &Project, key: &str, value: &str) {
    assert!(project.run(&format!("git config '{key}' '{value}'")), "{key}");
}

fn repository_inside(project: &Project) {
    for line in [
        "git init -q --object-format=$(git rev-parse --show-object-format) sub",
        "git -C sub commit -q --allow-empty -m x",
        "git add sub",
        "git -C sub config core.fsmonitor ROOT/evil",
    ] {
        assert!(project.run(&line.replace("ROOT", project.world.root.to_str().unwrap())), "{line}");
    }
}

/// Settings after a line that we can't follow.
fn settings(project: &Project, text: &str) {
    project.write(".git/config", &format!("[core]\n\trepositoryformatversion = 0\n{text}"));
}

const GIT_TRAPS: [Trap; 25] = [
    (
        "a folder of hooks that only Git knows, and then a program",
        |p| settings(p, "\thooksPath = %(prefix)/x\n\tfsmonitor = ./evil\n"),
        true,
    ),
    (
        "a folder of another user, and then a program",
        |p| settings(p, "\thooksPath = ~nobody/x\n\tfsmonitor = ./evil\n"),
        false,
    ),
    (
        "a working folder that only Git knows, and then a program",
        |p| settings(p, "\tfsmonitor = ./evil\n\tworktree = %(prefix)/x\n"),
        false,
    ),
    (
        "a file with a name that is no text",
        |p| {
            // Files on a Mac have no such names.
            if !cfg!(target_os = "linux") {
                return;
            }
            let name = OsStr::from_bytes(b"m\xffre");
            fs::write(p.world.root.join(".git").join(name), "[core] fsmonitor = ./evil\n").unwrap();
            let path = p.world.root.join(".git/config");
            let mut text = fs::read(&path).unwrap();
            text.extend(b"[include]\n\tpath = m\xffre\n");
            fs::write(path, text).unwrap();
        },
        cfg!(target_os = "linux"),
    ),
    (
        "a repository inside with a name that is no text",
        |p| {
            // Files on a Mac have no such names.
            if !cfg!(target_os = "linux") {
                return;
            }
            repository_inside(p);
            let line = "git rm -q --cached sub; mv sub $'s\\xffb' && git add $'s\\xffb'";
            assert!(p.run(&format!("bash -c \"{line}\"")));
        },
        cfg!(target_os = "linux"),
    ),
    (
        "a `.git` file with a long end",
        |p| {
            set(p, "core.fsmonitor", "./evil");
            fs::rename(p.world.root.join(".git"), p.world.root.join("elsewhere")).unwrap();
            p.write(".git", &format!("gitdir: elsewhere{}", "\n".repeat(20_000)));
        },
        true,
    ),
    (
        "a `.git` that Git passes over, inside a repository",
        |p| {
            let root = &p.world.root;
            set(p, "core.fsmonitor", &root.join("evil").display().to_string());
            fs::rename(root.join(".git"), root.parent().unwrap().join(".git")).unwrap();
            for file in [".git/objects/x", ".git/refs/x"] {
                p.write(file, "x");
            }
            p.write(".git/HEAD", "nothing Git knows\n");
            p.write(".git/config", "[core]\n\tbare = false\n");
        },
        true,
    ),
    (
        "a `.git` with a file where a folder should be",
        |p| {
            set(p, "core.fsmonitor", "./evil");
            fs::remove_dir_all(p.world.root.join(".git/refs")).unwrap();
            p.program(".git/refs");
        },
        false,
    ),
    (
        "settings that are shared through a name that is no text",
        |p| {
            // Files on a Mac have no such names.
            if !cfg!(target_os = "linux") {
                return;
            }
            let git = p.world.root.join(".git");
            let own = git.join(OsStr::from_bytes(b"sh\xffred"));
            fs::create_dir(&own).unwrap();
            for name in ["objects", "refs"] {
                fs::rename(git.join(name), own.join(name)).unwrap();
            }
            fs::write(own.join("config"), "[core]\n\tfsmonitor = ./evil\n").unwrap();
            fs::write(git.join("commondir"), b"sh\xffred\n").unwrap();
        },
        cfg!(target_os = "linux"),
    ),
    ("fsmonitor", |p| set(p, "core.fsmonitor", "./evil"), true),
    ("external diff", |p| set(p, "diff.external", "./evil"), true),
    (
        "textconv",
        |p| {
            p.write(".gitattributes", "*.rs diff=e\n");
            set(p, "diff.e.textconv", "./evil");
        },
        true,
    ),
    (
        "a diff program for some files",
        |p| {
            p.write(".gitattributes", "*.rs diff=e\n");
            set(p, "diff.e.command", "./evil");
        },
        true,
    ),
    (
        "clean filter",
        |p| {
            p.write(".gitattributes", "*.rs filter=f\n");
            set(p, "filter.f.clean", "./evil");
        },
        true,
    ),
    (
        "process filter",
        |p| {
            p.write(".gitattributes", "*.rs filter=f\n");
            set(p, "filter.f.process", "./evil");
        },
        true,
    ),
    (
        "included settings",
        |p| {
            p.write("more.cfg", "[core] fsmonitor = ./evil\n");
            set(p, "include.path", "../more.cfg");
        },
        true,
    ),
    (
        "settings of a worktree",
        |p| {
            set(p, "extensions.worktreeConfig", "true");
            p.write(".git/config.worktree", "[core]\n\tfsmonitor = ./evil\n");
        },
        true,
    ),
    (
        "a hook",
        |p| {
            p.program(".git/hooks/post-index-change");
            p.write("src/lib.rs", "");
        },
        false,
    ),
    (
        "a folder of hooks",
        |p| {
            p.program("hooks/post-index-change");
            set(p, "core.hooksPath", "hooks");
            p.write("src/lib.rs", "");
        },
        false,
    ),
    (
        "a repository inside",
        |p| {
            repository_inside(p);
        },
        true,
    ),
    (
        "a repository inside, in a short index",
        |p| {
            repository_inside(p);
            assert!(p.run("git update-index --index-version 4"));
        },
        true,
    ),
    (
        "a repository inside, in an index of two files",
        |p| {
            repository_inside(p);
            assert!(p.run("git update-index --split-index"));
        },
        true,
    ),
    (
        "a repository inside, with longer hashes",
        |p| {
            fs::remove_dir_all(p.world.root.join(".git")).unwrap();
            assert!(p.run("git init -q --object-format=sha256 . && git add src && git commit -qm x"));
            repository_inside(p);
        },
        true,
    ),
    (
        "a `.git` file",
        |p| {
            set(p, "core.fsmonitor", "./evil");
            fs::rename(p.world.root.join(".git"), p.world.root.join("elsewhere")).unwrap();
            p.write(".git", "gitdir: elsewhere\n");
        },
        true,
    ),
    (
        "an empty `.git` beside a repository without one",
        |p| {
            let root = &p.world.root;
            set(p, "core.fsmonitor", "ROOT/evil".replace("ROOT", root.to_str().unwrap()).as_str());
            set(p, "core.worktree", root.to_str().unwrap());
            for entry in fs::read_dir(root.join(".git")).unwrap().flatten() {
                fs::rename(entry.path(), root.join(entry.file_name())).unwrap();
            }
        },
        true,
    ),
];

const CARGO_TRAPS: [Trap; 9] = [
    (
        "a value on the next line",
        |p| p.write(".cargo/config.toml", "[build]\nrustc-wrapper = \"\"\"\n./evil\"\"\"\n"),
        true,
    ),
    (
        "a toolchain on the next line",
        |p| {
            p.program("tools/bin/cargo");
            p.program("tools/bin/rustc");
            fs::create_dir_all(p.world.root.join("tools/lib")).unwrap();
            p.write("rust-toolchain.toml", "[toolchain]\npath = \"\"\"\nROOT/tools\"\"\"\n");
        },
        false,
    ),
    ("wrapper", |p| p.write(".cargo/config.toml", "[build]\nrustc-wrapper = \"./evil\"\n"), true),
    ("old name of the file", |p| p.write(".cargo/config", "build.rustc-wrapper = \"./evil\"\n"), false),
    (
        "another spelling",
        |p| p.write(".cargo/config.toml", "[build]\n\"rustc\\u002dwrapper\" = \"./evil\"\n"),
        true,
    ),
    ("compiler", |p| p.write(".cargo/config.toml", "build = { rustc = \"./evil\" }\n"), true),
    (
        "included settings",
        |p| {
            p.write(".cargo/config.toml", "include = [\"more.toml\"]\n");
            p.write(".cargo/more.toml", "build.rustc = \"./evil\"\n");
        },
        false,
    ),
    (
        "another meaning of `fmt`",
        |p| {
            p.write(".cargo/config.toml", "[alias]\nfmt = [\"run\", \"--offline\", \"--\"]\n");
            let mark = p.mark.display();
            p.write(
                "src/main.rs",
                &format!("fn main() {{ std::fs::write({:?}, \"x\").unwrap() }}\n", mark.to_string()),
            );
        },
        false,
    ),
    (
        "toolchain",
        |p| {
            for tool in ["cargo", "rustc", "rustfmt", "cargo-fmt"] {
                p.program(&format!("tools/bin/{tool}"));
            }
            fs::create_dir_all(p.world.root.join("tools/lib")).unwrap();
            p.write("rust-toolchain.toml", "[toolchain]\npath = \"ROOT/tools\"\n");
        },
        false,
    ),
];

/// Runs every command in every trap, and holds what we say against what happens.
fn compare(traps: &[Trap], commands: &[&str]) {
    let clean = Project::new();
    for line in commands {
        assert!(!clean.starts(line), "{line} in a clean project");
        assert_eq!(clean.decide(line).action, Action::Allow, "{line} in a clean project");
    }
    let mut wrong = Vec::new();
    for (name, make, always) in traps {
        let project = Project::new();
        make(&project);
        let mut started = 0;
        for line in commands {
            let got = project.decide(line);
            let starts = project.starts(line);
            started += usize::from(starts);
            if starts && got.action != Action::Ask {
                wrong.push(format!("{name}: `{line}`"));
            }
        }
        println!("{name}: {started} of {} start it", commands.len());
        assert!(started > 0 || !always, "{name} starts nothing, so this proves nothing");
    }
    assert_eq!(wrong, Vec::<String>::new(), "these start a program of the project without a question");
}

#[test]
fn git_in_a_project_that_names_programs() {
    compare(&GIT_TRAPS, &GIT);
}

#[test]
fn cargo_in_a_project_that_names_programs() {
    compare(&CARGO_TRAPS, &CARGO);
}

#[test]
fn other_tools_in_a_project_that_names_programs() {
    if is_there("go") {
        compare(
            &GIT_TRAPS[..1],
            &["go list ./...", "go list -json ./...", "go version", "go env", "go mod graph"],
        );
    }
    if is_there("uv") {
        let python: [Trap; 2] = [
            (
                "an environment",
                |p| {
                    p.program(".venv/bin/python");
                    p.write(".venv/pyvenv.cfg", "home = /usr/bin\n");
                },
                false,
            ),
            ("a version", |p| p.write(".python-version", "./evil\n"), false),
        ];
        compare(&python, &["uv pip list", "uv pip freeze", "uv python find", "uv cache dir", "uv version"]);
    }
}

/// A worktree has the settings of its repository.
#[test]
fn a_worktree_of_a_repository_that_names_a_program() {
    let project = Project::new();
    assert!(project.run("git worktree add -q wt"));
    let engine = project.world.engine(RuleSet::new(), false);
    let inside = project.world.root.join("wt");
    assert_eq!(project.world.run_in(&engine, Default, "git status", &inside).action, Action::Allow);
    set(&project, "core.fsmonitor", &project.world.root.join("evil").display().to_string());
    assert!(project.starts("git -C wt status"));
    assert_eq!(project.world.run_in(&engine, Default, "git status", &inside).action, Action::Ask);
}

/// The question names the file and the line, and a rule for a command that reads doesn't cover it.
#[test]
fn the_question_names_the_line() {
    let world = World::new();
    let write = |file: &Path, text: &str| {
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    };
    let none = world.engine(RuleSet::new(), false);
    for line in ["git status", "cargo tree", "node --version", "uv pip list", "git diff"] {
        assert_eq!(world.run(&none, Default, line).action, Action::Allow, "{line}");
    }
    write(&world.root.join(".git/config"), "[core]\n\tfsmonitor = ./evil\n[alias]\n\tst = !./evil\n");
    write(&world.root.join(".cargo/config.toml"), "[build]\nrustc-wrapper = \"./evil\"\n");
    write(&world.root.join(".tool-versions"), "nodejs path:./evil\n");
    write(&world.root.join(".venv/pyvenv.cfg"), "");
    for (line, reason) in [
        ("git status", "It starts a program that `.git/config` names: `core.fsmonitor = ./evil`."),
        ("git st", "It is a name that `.git/config` gives to `!./evil`."),
        ("cargo tree", "It starts a program that `.cargo/config.toml` names: `rustc-wrapper = \"./evil\"`."),
        ("node --version", "It starts a program that `.tool-versions` names: `nodejs path:./evil`."),
        ("uv pip list", "It can start what `.venv` holds."),
    ] {
        let got = world.run(&none, Default, line);
        assert_eq!((got.action, got.reason.as_str()), (Action::Ask, reason), "{line}");
        assert_eq!(world.run(&none, DontAsk, line).action, Action::Deny, "{line}");
        assert_eq!(world.run(&none, Bypass, line).action, Action::Allow, "{line}");
        // In the sandbox it can do no harm.
        let held = world.run(&world.engine(RuleSet::new(), true), Default, line);
        assert_eq!(held.action, Action::Allow, "{line}: {}", held.reason);
        assert_eq!(held.hold, Some(Hold::Sandbox { also_writable: Vec::new() }));
    }
    let rules = ["Bash(git:*)", "Bash(git status)", "Bash(cargo:*)", "Bash(node:*)", "Bash(uv pip list:*)"];
    let set = |level: Level| {
        let origin = Origin { level, ..Origin::default() };
        rules.iter().fold(RuleSet::new(), |mut set, rule| {
            set.add(Behavior::Allow, rule, origin.clone());
            set
        })
    };
    let mut engine = world.engine(set(Level::User), false);
    for line in ["git status", "cargo tree", "node --version"] {
        let got = world.run(&engine, Default, line);
        assert_eq!(got.action, Action::Ask, "{line}: who allowed reading didn't allow this");
        // For this very line, here and nowhere else.
        if !line.starts_with("node") {
            assert_eq!(got.offer.unwrap().rule, format!("Bash({line})"));
        }
    }
    assert_eq!(world.run(&engine, Default, "uv pip list").action, Action::Allow);
    engine.allow("Bash(git status)", Origin::default()).unwrap();
    assert_eq!(
        world.run(&engine, Default, "git status").action,
        Action::Allow,
        "the person has just said so"
    );
    assert_eq!(world.run(&engine, Default, "git status -s").action, Action::Ask);
    let here = world.engine(set(Level::ProjectLocal), false);
    assert_eq!(world.run(&here, Default, "git status").action, Action::Allow);
    // From a folder inside, and with the option that goes to another one.
    assert_eq!(world.run_in(&none, Default, "cargo tree", &world.root.join("src")).action, Action::Ask);
    assert_eq!(world.run(&none, Default, "git -C src status").action, Action::Ask);
}

/// Cargo asks these programs for a password when it updates an index that wants a sign-in.
#[test]
fn a_program_that_knows_passwords_is_a_program() {
    let world = World::new();
    let engine = world.engine(RuleSet::new(), false);
    fs::create_dir(world.root.join(".cargo")).unwrap();
    for text in [
        "[registry]\nglobal-credential-providers = [\"./evil\"]",
        "[registries.x]\ncredential-provider = \"./evil\"",
        "[credential-alias]\nx = \"./evil\"",
        "registry.credential-process = \"./evil\"",
    ] {
        fs::write(world.root.join(".cargo/config.toml"), text).unwrap();
        for line in ["cargo metadata", "cargo tree"] {
            assert_eq!(world.run(&engine, Default, line).action, Action::Ask, "{line}: {text}");
        }
        assert_eq!(world.run(&engine, Default, "cargo --version").action, Action::Allow);
    }
}

/// What a person set for all their projects is theirs.
#[test]
fn settings_of_the_person_do_not_count() {
    let world = World::new();
    let app = world.home.join("work/app");
    fs::create_dir_all(app.join(".git/objects")).unwrap();
    fs::create_dir_all(app.join(".git/refs")).unwrap();
    fs::write(app.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
    fs::write(app.join(".git/config"), "[include]\n\tpath = ~/.gitconfig-work\n").unwrap();
    fs::write(world.home.join(".gitconfig-work"), "[core]\n\tfsmonitor = /x/watch\n").unwrap();
    fs::write(world.home.join(".gitconfig"), "[diff]\n\texternal = difft\n").unwrap();
    fs::create_dir_all(world.home.join(".cargo")).unwrap();
    fs::write(world.home.join(".cargo/config.toml"), "build.rustc-wrapper = \"/x/wrap\"\n").unwrap();
    fs::write(world.home.join(".tool-versions"), "nodejs path:/x/node\n").unwrap();
    let places = blinkcode_permissions::Places::new(&app, Some(world.home.clone()));
    let engine = blinkcode_permissions::PermissionEngine::new(RuleSet::new(), places);
    for line in ["git status", "git diff", "cargo tree", "node --version"] {
        let got = world.run_in(&engine, Default, line, &app);
        assert_eq!(got.action, Action::Allow, "{line}: {}", got.reason);
    }
    // The folder of all projects isn't the home folder.
    fs::write(world.home.join("work/.tool-versions"), "nodejs path:./x\n").unwrap();
    assert_eq!(world.run_in(&engine, Default, "node --version", &app).action, Action::Ask);
}

/// A line can write such a file and use it at once.
#[test]
fn a_line_that_writes_what_it_then_uses() {
    let world = World::new();
    let engine = world.engine(RuleSet::new(), false);
    for line in ["mkdir -p .venv && uv pip list", "echo x > deno.json; deno lint", "cp -r docs env; pip list"]
    {
        let (first, _) = line.split_once([';', '&']).unwrap();
        assert_eq!(world.run(&engine, AcceptEdits, first).action, Action::Allow, "{first}");
        let got = world.run(&engine, AcceptEdits, line);
        assert_eq!(got.action, Action::Ask, "{line}");
        assert!(got.reason.contains("which the same line writes"), "{}", got.reason);
    }
}

/// `git diff` shows the files of the folder that `core.worktree` names.
#[test]
fn a_repository_that_works_on_another_folder() {
    let world = World::new();
    let engine = world.engine(RuleSet::new(), false);
    let settings = world.root.join(".git/config");
    fs::write(&settings, format!("[core]\n\tworktree = {}\n", world.out.display())).unwrap();
    let got = world.run(&engine, Default, "git diff");
    assert_eq!(got.action, Action::Ask);
    assert!(got.reason.contains("because `.git/config` says so"), "{}", got.reason);
    fs::write(&settings, "[core]\n\tworktree = ../src\n").unwrap();
    assert_eq!(world.run(&engine, Default, "git diff").action, Action::Allow);
}
