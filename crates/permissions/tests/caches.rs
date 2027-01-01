//! Commands that a person would call needless to ask about: caches that a tool fills again, programs
//! that are there already, what the session made for a while, and names of files.
#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "a test may panic")]

mod common;

use std::{fs, os::unix::fs::symlink, path::Path, process::Command};

use blinkcode_config::Behavior;
use blinkcode_permissions::{Action, Action::*, RuleSet};
use blinkcode_protocol::PermissionMode::{self, AcceptEdits, Auto, Default, Plan};
use common::World;

fn git(world: &World, args: &[&str]) {
    git_in(&world.root, args);
}

fn git_in(folder: &Path, args: &[&str]) {
    let mut command = Command::new("git");
    command.args(["-c", "user.name=a", "-c", "user.email=a@example.com"]).args(args);
    command.current_dir(folder).env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1");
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

    // On a disk that takes `Docs` and `docs` for the same, Git can have written down the other one. And
    // with letters that can be written in two ways nobody here knows how it did.
    let world = project("build\ndist\n");
    for name in ["docs/build/x", "lib/build/x", "Café/dist/x", "caf\u{65}\u{301}/dist/x"] {
        put(&world, name, "x");
    }
    assert!(!asks(&world, "rm -rf docs/build"));
    git(&world, &["add", "docs/a.md"]);
    let sum = "e69de29bb2d1d6434b8b29ae775ad8c2e48c5391";
    git(&world, &["update-index", "--add", "--cacheinfo", &format!("100644,{sum},Docs/Build/kept.md")]);
    assert!(asks(&world, "rm -rf docs/build") && !asks(&world, "rm -rf lib/build"));
    assert!(asks(&world, "rm -rf Café/dist") && asks(&world, "rm -rf caf\u{65}\u{301}/dist"));
    let world = project("build\n!Build\n");
    put(&world, "build/x", "x");
    assert!(asks(&world, "rm -rf build"), "on such a disk the second line takes it out again");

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

/// The sandbox hides a refused file on the disk. Git has another copy of it, when it was committed.
#[test]
fn a_refused_file_in_the_repository_is_a_question() {
    let world = project(".env\n");
    for name in ["secrets/a.txt", ".env", "src/b.rs"] {
        put(&world, name, "x");
    }
    git(&world, &["add", "secrets/a.txt", "src/b.rs"]);
    git(&world, &["commit", "-qm", "x"]);
    let engine = |rule: &str| world.engine(RuleSet::new().with(Behavior::Deny, rule), true);
    let refusing = engine("Read(./secrets/**)");
    let shows = [
        "git show",
        "git show HEAD",
        "git log -p",
        "git log -p -3 --stat",
        "git diff HEAD~1",
        "git diff",
        "git stash show -p",
        "git grep x HEAD",
        "git grep --cached x",
        "git archive HEAD | tar xO",
        "git cat-file --batch-all-objects --batch",
        "git checkout-index --prefix=out/ -a",
        "git show HEAD -- secrets src",
        "git show HEAD -- '*'",
        "git show HEAD -- '*.txt'",
        "git diff HEAD -- :/",
        "git show HEAD -- $X",
    ];
    for line in shows {
        for mode in [Default, AcceptEdits] {
            let got = world.run(&refusing, mode, line);
            assert!(got.action != Allow, "{mode:?} {line}");
            assert!(got.action == Deny || got.reason.contains("secrets"), "{mode:?} {line}: {}", got.reason);
        }
    }
    for line in [
        "git show --stat",
        "git log --oneline -5",
        "git log",
        "git diff --name-only HEAD~1",
        "git show HEAD:src/b.rs",
        "git show HEAD -- src",
        "git diff HEAD -- src/b.rs",
        "git grep x",
        "git status",
    ] {
        let got = world.run(&refusing, Default, line);
        assert_eq!(got.action, Allow, "{line}: {}", got.reason);
    }
    // Nobody is asked about a file that Git never had.
    let usual = engine("Read(.env)");
    for line in ["git show", "git log -p", "git diff HEAD~1", "git stash show -p"] {
        assert_eq!(world.run(&usual, Default, line).action, Allow, "{line}");
    }
}

/// What Python wrote goes without a list of Git, and with one tracked or other file in it it stays.
#[test]
fn a_folder_with_nothing_but_bytecode() {
    let world = project("");
    let says = |line: &str| said(&world, AcceptEdits, line);
    put(&world, "src/__pycache__/a.cpython-312.pyc", "x");
    put(&world, "__pycache__/a.cpython-312.pyc", "x");
    assert_eq!(says("rm -rf __pycache__ src/__pycache__; git status --short"), Allow);
    put(&world, "__pycache__/notes.md", "x");
    assert_eq!((says("rm -rf __pycache__"), says("rm -rf src/__pycache__")), (Ask, Allow));
    git(&world, &["add", "-f", "src/__pycache__/a.cpython-312.pyc"]);
    assert_eq!(says("rm -rf src/__pycache__"), Ask, "a tracked file");
    put(&world, "lib/__pycache__/deeper/a.pyc", "x");
    symlink(world.root.join("README.md"), world.root.join("docs/__pycache__")).unwrap();
    assert_eq!((says("rm -rf lib/__pycache__"), says("rm -rf docs/__pycache__")), (Ask, Ask));
    fs::remove_dir_all(world.root.join(".git")).unwrap();
    fs::remove_file(world.root.join("__pycache__/notes.md")).unwrap();
    assert_eq!(says("rm -rf __pycache__"), Allow, "without a repository nothing is tracked");
}

/// A folder for a while: it goes without a question when a command of this session made it.
#[test]
fn what_the_session_made_for_a_while() {
    let world = World::new();
    let temp = tempfile::tempdir().unwrap();
    let at = |name: &str| temp.path().join(name).display().to_string();
    let engine = world.engine(RuleSet::new(), true);
    let says = |line: &str| world.run(&engine, AcceptEdits, line).action;
    let run = |line: &str| {
        assert_eq!(says(line), Allow, "{line}");
        engine.begins(line, &world.root);
        assert!(Command::new("sh").args(["-c", line]).current_dir(&world.root).status().unwrap().success());
    };
    fs::create_dir(at("theirs")).unwrap();
    run(&format!("mkdir -p {} {}/deep {}", at("theirs"), at("mine"), at("copy")));
    run(&format!("cp README.md {}", at("copy/x")));

    for line in ["rm -rf @mine", "rm -rf @mine/deep", "rm -rf @copy @mine && ls", "rm -r @copy/x"] {
        assert_eq!(says(&line.replace('@', &at(""))), Allow, "{line}");
    }
    for line in [
        "rm -rf @theirs",
        "rm -rf @mine @theirs",
        "rm -rf @",
        "rm -rf @mine/../theirs",
        "rm -rf @m*",
        "rm -rf \"$X\"",
        "cd @theirs && rm -rf .",
        "rm -rf @mine src",
    ] {
        assert_eq!(says(&line.replace('@', &at(""))), Ask, "{line}");
    }
    // Nothing is there, so nothing is lost, unless something is moved there first.
    assert_eq!(says(&format!("rm -rf {0} && mkdir {0} && cp README.md {0}", at("new"))), Allow);
    let new = at("new");
    for line in [
        "rm -rf @",
        "mkdir -p @/a && touch @/a/x && ls @ && rm -rf @",
        "cat README.md; echo x > names.txt; rm -rf @",
        "rm -rf @; python3 make.py @",
    ] {
        assert_eq!(says(&line.replace('@', &new)), Allow, "{line}");
    }
    for line in [
        "mv src @ && rm -rf @",
        "ln -s ROOT/src @ && rm -rf @",
        "cp -a links/out @; rm -rf @",
        "mkdir @ && tar -xf x.tar -C @ && rm -rf @",
        "unzip -d @ x.zip; rm -rf @",
        "python3 make.py; rm -rf @",
        "./x.sh & rm -rf @",
        "for i in 1 2; do rm -rf @; python3 make.py; done",
        "f() { rm -rf @; }; python3 make.py; f",
        "rm -rf @ | python3 make.py",
        "git clone https://example.com/x @; rm -rf @",
        "docker ps; rm -rf @",
    ] {
        assert_eq!(says(&world.fill(&line.replace('@', &new))), Ask, "{line}");
    }
    // One that is ours goes whatever ran before, except when something was moved into it.
    assert_eq!(says(&format!("python3 make.py; rm -rf {}", at("copy"))), Allow);
    assert_eq!(says(&format!("mv src {0}/; rm -rf {0}", at("copy"))), Ask);
    symlink(at("mine"), at("link")).unwrap();
    symlink(at("nowhere"), at("dangling")).unwrap();
    assert_eq!(
        (says(&format!("rm -rf {}", at("link"))), says(&format!("rm -rf {}", at("dangling")))),
        (Ask, Ask)
    );
    // Somebody else made one of the same name since.
    fs::create_dir(at("stranger")).unwrap();
    fs::remove_dir_all(at("mine")).unwrap();
    fs::rename(at("stranger"), at("mine")).unwrap();
    assert_eq!(says(&format!("rm -rf {}", at("mine"))), Ask);
    // Another session knows nothing of it, and without the sandbox each command asks.
    let other = world.engine(RuleSet::new(), true);
    assert_eq!(world.run(&other, AcceptEdits, &format!("rm -rf {}", at("copy"))).action, Ask);
}

/// Names of files are no secret from a command that could list them in the sandbox anyway.
#[test]
fn names_of_files_outside_the_project() {
    let world = World::new();
    let says = |line: &str| said(&world, Default, &world.fill(line));
    for line in [
        "find / -maxdepth 3 -name pytest 2>/dev/null | head",
        "find .. -name AGENTS.md -print",
        "find HOME -name '*.md' | grep -v node_modules | sort | head -20",
        "rg --files -g AGENTS.md .. | head -50",
        "fd -e md . HOME",
        "find / -name x > names.txt; find OUT -type f | wc -l",
    ] {
        let expected = if line.contains("names.txt") { Ask } else { Allow };
        assert_eq!(says(line), expected, "{line}");
        assert_eq!(said(&world, AcceptEdits, &world.fill(line)), Allow, "{line}");
    }
    for line in [
        "find OUT -name '*.txt' -exec cat {} +",
        "find OUT -name '*.txt' | xargs cat",
        "find OUT -name '*.txt' | head -1 | xargs cat",
        "find OUT -name '*.txt' | grep secret -r OUT",
        "find OUT -name '*.txt' | while read f; do cat \"$f\"; done",
        "for f in $(find OUT -name '*.txt'); do cat \"$f\"; done",
        "cat $(find OUT -name '*.txt')",
        "cat < <(find OUT -name '*.txt')",
        "find OUT -fprint names.txt",
        "find OUT -name x > OUT/names",
        "rg --files --pre cat OUT",
        "rg hush OUT",
        "rg -l hush OUT",
        "ls OUT",
    ] {
        assert_eq!(says(line), Ask, "{line}");
    }
    // Where a rule or the place itself closes it, nothing changes, and neither without the sandbox.
    assert_eq!(says("find HOME/.ssh -type f"), Deny);
    let open = world.engine(RuleSet::new(), false);
    assert_eq!(world.run(&open, Default, "find .. -name AGENTS.md").action, Ask);
}

/// What Git has is looked up once and kept until it writes its index anew.
#[test]
fn what_git_has_is_known_anew_as_soon_as_it_changes() {
    let world = project("");
    for name in ["src/b.rs", "secrets/a.txt"] {
        put(&world, name, "x");
    }
    let commit = |args: &[&str]| {
        git(&world, args);
        git(&world, &["commit", "-qm", "x"]);
    };
    commit(&["add", "src/b.rs"]);
    let engine = world.engine(RuleSet::new().with(Behavior::Deny, "Read(./secrets/**)"), true);
    let twice = |line: &str| [(); 2].map(|()| world.run(&engine, Default, line).action);
    assert_eq!(twice("git show"), [Allow, Allow]);
    // Git writes it in each of its forms, and in each the file is found.
    for version in ["2", "3", "4"] {
        git(&world, &["update-index", "--index-version", version]);
        commit(&["add", "secrets/a.txt"]);
        assert_eq!(twice("git show"), [Ask, Ask], "version {version}");
        commit(&["rm", "-q", "--cached", "secrets/a.txt"]);
        assert_eq!(twice("git show"), [Allow, Allow], "version {version}");
    }
    commit(&["add", "secrets/a.txt"]);
    fs::remove_file(world.root.join("secrets/a.txt")).unwrap();
    assert_eq!(twice("git diff"), [Ask, Ask], "it shows what was in it");
    commit(&["rm", "-q", "--cached", "secrets/a.txt"]);

    // One that can't be read may have anything in it.
    git(&world, &["update-index", "--split-index"]);
    assert_eq!(twice("git show"), [Ask, Ask], "a part of it lies in another file");
    git(&world, &["update-index", "--no-split-index"]);
    assert_eq!(twice("git show"), [Allow, Allow]);
    let index = world.root.join(".git/index");
    let whole = fs::read(&index).unwrap();
    for broken in [&whole[..whole.len() - 1], b"DIRC", b"", &[whole.as_slice(), b"x"].concat()] {
        fs::write(&index, broken).unwrap();
        assert_eq!(twice("git show"), [Ask, Ask], "{} bytes", broken.len());
        assert_eq!(world.run(&world.engine(RuleSet::new(), true), Default, "git show").action, Allow);
    }
}

/// The longer numbers of a repository with SHA-256 stand in its index in another place.
#[test]
fn a_repository_with_longer_numbers_is_read_too() {
    let world = World::new();
    fs::remove_dir_all(world.root.join(".git")).unwrap();
    git(&world, &["init", "-q", "--object-format=sha256"]);
    put(&world, "secrets/a.txt", "x");
    let engine = world.engine(RuleSet::new().with(Behavior::Deny, "Read(./secrets/**)"), true);
    for version in ["2", "4"] {
        git(&world, &["add", "src/main.rs"]);
        git(&world, &["update-index", "--index-version", version]);
        assert_eq!(world.run(&engine, Default, "git diff HEAD").action, Allow, "version {version}");
        git(&world, &["add", "secrets/a.txt"]);
        let got = world.run(&engine, Default, "git diff HEAD");
        assert!(got.action == Ask && got.reason.contains("a.txt"), "version {version}: {}", got.reason);
        git(&world, &["rm", "-q", "--cached", "secrets/a.txt"]);
    }
}

/// The repository that counts is the one that Git takes, with those that belong to it. Where a variable or an option
/// names another one, nobody looks for it: it counts as one that has the file.
#[test]
fn the_repository_that_git_takes_is_the_one_that_counts() {
    let world = project("");
    for name in ["src/b.rs", "inner/secrets/i.txt", "inner/b.rs", "plain/b.rs"] {
        put(&world, name, "x");
    }
    for (folder, files) in [(".", "src"), ("inner", "."), ("plain", ".")] {
        let folder = world.root.join(folder);
        for args in [&["init", "-q"][..], &["add", files], &["commit", "-qm", "x"]] {
            git_in(&folder, args);
        }
    }
    git(&world, &["worktree", "add", "-q", "-b", "side", "side"]);
    put(&world, "side/secrets/s.txt", "x");
    git_in(&world.root.join("side"), &["add", "secrets"]);
    let engine = world.engine(RuleSet::new().with(Behavior::Deny, "Read(./secrets/**)"), true);
    let check = |lines: &[&str], wanted: Action| {
        for line in lines {
            let got = world.run(&engine, Default, line);
            assert_eq!(got.action, wanted, "{line}: {}", got.reason);
        }
    };
    check(
        &["git show", "git log -p", "cd plain && git show", "git -C plain show", "cd src; git diff HEAD"],
        Allow,
    );
    check(
        &[
            "git -C inner show",
            "cd inner && git show",
            "cd inner/secrets; git log -p",
            "git -C inner/secrets show",
            "git --git-dir=inner/.git show",
            "git --git-dir inner/.git --work-tree inner show",
            "git --git-dir=plain/.git show",
            "GIT_DIR=inner/.git git show",
            "env GIT_DIR=inner/.git git show",
            "export GIT_DIR=inner/.git; git show",
            "export GIT_DIR=inner/.git && cd src && git log -p",
            "GIT_INDEX_FILE=x git diff --cached",
            "export $X; git show",
            "export $X=inner/.git && git show",
            "cd $X && git show",
            "git submodule foreach git show",
            "git submodule foreach --recursive 'git log -p'",
            "git -C side show",
            "cd side && git diff HEAD",
        ],
        Ask,
    );
    check(
        &[
            "git --git-dir=inner/.git log --oneline",
            "git submodule foreach git status -s",
            "export PATH=$X; git show",
            "export LANG=C; git show",
        ],
        Allow,
    );

    // Through a link it is the same one, and a rule can name the real place.
    symlink("inner", world.root.join("linked")).unwrap();
    let exact = world.engine(RuleSet::new().with(Behavior::Deny, "Read(/inner/secrets/**)"), true);
    for line in ["cd linked && git show", "git -C linked show"] {
        assert_eq!(world.run(&exact, Default, line).action, Ask, "{line}");
    }

    git(&world, &["-c", "advice.addEmbeddedRepo=false", "add", "plain"]);
    git(&world, &["commit", "-qm", "x"]);
    check(&["git show --submodule=diff", "git diff --submodule=diff"], Allow);
    git(&world, &["-c", "advice.addEmbeddedRepo=false", "add", "inner"]);
    git(&world, &["commit", "-qm", "x"]);
    check(&["git show --submodule=diff", "git diff --submodule=diff HEAD~1", "git log -p"], Ask);
}

/// A repository that lies in a refused folder holds nothing else, and no name in it says so. As one that belongs to the
/// one around it, its files come out there.
#[test]
fn a_repository_in_a_refused_folder_is_refused_as_a_whole() {
    let world = project("secrets/\n");
    for name in ["src/b.rs", "secrets/lib/a.txt"] {
        put(&world, name, "x");
    }
    git(&world, &["add", "src/b.rs"]);
    git(&world, &["commit", "-qm", "x"]);
    for args in [&["init", "-q"][..], &["add", "."], &["commit", "-qm", "x"]] {
        git_in(&world.root.join("secrets/lib"), args);
    }
    let engines = ["Read(**/secrets/**)", "Read(./secrets/**)", "Read(**/SECRETS/**)", "Read(**/secr*/**)"]
        .map(|rule| world.engine(RuleSet::new().with(Behavior::Deny, rule), true));
    let check = |lines: &[&str], is_free: bool| {
        for (line, engine) in lines.iter().flat_map(|line| engines.iter().map(move |engine| (line, engine))) {
            let got = world.run(engine, Default, line);
            assert_eq!(got.action == Allow, is_free, "{line}: {}", got.reason);
        }
    };
    check(&["cd secrets/lib && git show", "git -C secrets/lib log -p"], false);
    check(&["git show --submodule=diff", "git log -p"], true);
    git(&world, &["-c", "advice.addEmbeddedRepo=false", "add", "-f", "secrets/lib"]);
    git(&world, &["commit", "-qm", "x"]);
    check(&["git show --submodule=diff", "git log -p --submodule=diff"], false);
}

/// Each way to show what is in a file counts, and a path can mean another file than the one of that name here.
#[test]
fn every_form_of_what_git_shows_counts() {
    let world = project("");
    for name in ["src/b.rs", "secrets/a.txt"] {
        put(&world, name, "x");
    }
    git(&world, &["add", "."]);
    git(&world, &["commit", "-qm", "x"]);
    let engine = world.engine(RuleSet::new().with(Behavior::Deny, "Read(./secrets/**)"), true);
    for (lines, wanted) in [
        (
            &[
                "git log --remerge-diff",
                "git log --dd",
                "git log --patch-with-raw",
                "git log --diff-merges=on",
                "git format-patch --stdout HEAD~1",
                "git status -v",
                "git --work-tree=src show HEAD -- src",
                "git -c core.worktree=src show HEAD -- src",
                "git -c Core.WorkTree=src show HEAD -- src",
                "git --icase-pathspecs show HEAD -- src",
                "GIT_WORK_TREE=src git show HEAD -- src",
                "export GIT_ICASE_PATHSPECS=1; git show HEAD -- src",
            ][..],
            Ask,
        ),
        (
            &[
                "git log --stat",
                "git status",
                "git show HEAD -- src",
                "git -c color.ui=false show HEAD:src/b.rs",
            ],
            Allow,
        ),
    ] {
        for line in lines {
            let got = world.run(&engine, Default, line);
            assert_eq!(got.action, wanted, "{line}: {}", got.reason);
            assert!(wanted == Allow || got.reason.contains("secrets"), "{line}: {}", got.reason);
        }
    }
}
