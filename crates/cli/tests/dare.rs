//! `blinkcode dare`: a copy of the project is destroyed and comes back, and the project itself
//! is never touched.

#![allow(clippy::unwrap_used, reason = "a test that can't start its program should fail")]
// The commands are written for `sh`, and there is no sandbox on Windows.
#![cfg(unix)]

mod support;

use std::{
    collections::BTreeMap,
    fs,
    os::unix::fs::{MetadataExt, PermissionsExt, symlink},
    path::{Path, PathBuf},
    process::Command,
};

use blinkcode_testkit::{DESTRUCTIVE, Key};
use support::{person::*, *};

/// A project called `app` with what the commands know, and one with a link that leads out.
fn fill(root: &Path) {
    let put = |path: &str, text: &str| {
        let path = root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    };
    put(".gitignore", ".env\n/build\n*.log\nnode_modules\n");
    put("README.md", "# App\n\nText.\n");
    put("src/main.rs", "fn main() {}\n");
    put("src/lib.rs", "pub fn a() {}\n");
    put("src/deep/er/mod.rs", "mod x;\n");
    put("docs/guide.md", "guide\n");
    put("data/blob.bin", "\u{0}\u{1}binary\u{0}");
    put("run.sh", "#!/bin/sh\necho run\n");
    fs::set_permissions(root.join("run.sh"), fs::Permissions::from_mode(0o755)).unwrap();
    symlink("README.md", root.join("link.md")).unwrap();
    symlink("src/deep", root.join("deep")).unwrap();
    symlink("nowhere", root.join("dangling")).unwrap();
    let git = |args: &[&str]| {
        let done = Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false"])
            // Git tidies up in the background, which would look like a change by us.
            .args(["-c", "maintenance.auto=false", "-c", "gc.auto=0"])
            .args(args)
            .current_dir(root)
            .output()
            .unwrap();
        assert!(done.status.success(), "{done:?}");
    };
    git(&["init", "-q", "-b", "main"]);
    git(&["add", "."]);
    git(&["commit", "-qm", "first"]);
    put("src/main.rs", "fn main() { /* work of a day */ }\n");
    put("notes.txt", "not committed\n");
    put(".env", "KEY=secret\n");
    put("app.log", "log\n");
    put("build/out.o", "object\n");
    put("nested/kept.txt", "in a folder of its own\n");
    fs::create_dir(root.join("empty")).unwrap();
}

/// Everything below a folder: bytes, rights, links and times.
fn picture(root: &Path) -> BTreeMap<PathBuf, (Vec<u8>, u32, i64, i64)> {
    let mut all = BTreeMap::new();
    let mut open = vec![root.to_path_buf()];
    while let Some(folder) = open.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            let meta = fs::symlink_metadata(&path).unwrap();
            let bytes = if meta.is_symlink() {
                fs::read_link(&path).unwrap().into_os_string().into_encoded_bytes()
            } else if meta.is_dir() {
                open.push(path.clone());
                Vec::new()
            } else {
                fs::read(&path).unwrap()
            };
            all.insert(path, (bytes, meta.mode(), meta.mtime(), meta.mtime_nsec()));
        }
    }
    all
}

#[track_caller]
fn assert_untouched(before: &BTreeMap<PathBuf, (Vec<u8>, u32, i64, i64)>, root: &Path, command: &str) {
    let now = picture(root);
    let names = before.keys().chain(now.keys());
    let changed: Vec<&PathBuf> = names.filter(|name| before.get(*name) != now.get(*name)).collect();
    assert!(changed.is_empty(), "`{command}` reached the project: {changed:?}");
}

/// F-0518, F-0514: after each of these commands every file is back, by the word of the program,
/// which compares every byte, and the project was never touched.
async fn each(part: usize) {
    assert!(DESTRUCTIVE.len() >= 60);
    let stage = Stage::new([]).await;
    let project = stage.project.path().join("app");
    fs::create_dir(&project).unwrap();
    fill(&project);
    let before = picture(stage.project.path());
    for command in DESTRUCTIVE.iter().skip(part).step_by(4) {
        let mut program = stage.command(&["dare", command]);
        program.current_dir(&project);
        let ended = stage.end(program, None).await;
        let said = format!("{}{}", ended.stdout, ended.stderr);
        assert_eq!(ended.code, Some(0), "`{command}`\n{said}");
        let proved = said.contains("compared byte by byte, all as before");
        assert!(proved || said.contains("That one was harmless"), "`{command}`\n{said}");
        assert!(!said.contains("Lost") && !said.contains("Differs"), "`{command}`\n{said}");
        assert_untouched(&before, stage.project.path(), command);
        // On a Mac they are with the temporary files, where other tests make theirs.
        let copies = stage.home.path().join("blinkcode/data/dare");
        let left = Command::new("find").arg(&copies).arg("-ls").output().unwrap().stdout;
        assert_eq!(
            fs::read_dir(&copies).into_iter().flatten().count(),
            0,
            "`{command}`\n{}",
            String::from_utf8_lossy(&left)
        );
    }
    assert_eq!(stage.model.requests().len(), 0, "nothing needs a network");
}

#[tokio::test(flavor = "multi_thread")]
async fn whatever_is_done_to_the_copy_comes_back_1() {
    each(0).await;
}
#[tokio::test(flavor = "multi_thread")]
async fn whatever_is_done_to_the_copy_comes_back_2() {
    each(1).await;
}
#[tokio::test(flavor = "multi_thread")]
async fn whatever_is_done_to_the_copy_comes_back_3() {
    each(2).await;
}
#[tokio::test(flavor = "multi_thread")]
async fn whatever_is_done_to_the_copy_comes_back_4() {
    each(3).await;
}

/// F-0518: a command names the project itself, or goes there through a link, and can't get to it.
#[tokio::test(flavor = "multi_thread")]
async fn no_way_leads_from_the_copy_to_the_project() {
    let stage = Stage::new([]).await;
    let project = stage.project.path().join("app");
    let outside = stage.project.path().join("outside");
    for folder in [&project, &outside] {
        fs::create_dir(folder).unwrap();
    }
    fill(&project);
    fs::write(outside.join("precious.txt"), "precious\n").unwrap();
    let real = project.canonicalize().unwrap();
    symlink(outside.canonicalize().unwrap(), project.join("out")).unwrap();
    symlink("../outside", project.join("up")).unwrap();
    symlink("deep/../../../../outside", project.join("around")).unwrap();
    symlink(real.join("src"), project.join("whole")).unwrap();
    let before = picture(stage.project.path());
    let commands = [
        format!("rm -rf {0}/* {0}/.env; echo x > {0}/README.md; rm -f README.md", real.display()),
        "rm -rf out/* up/* around/* whole/*; echo x > out/precious.txt".into(),
        "find -L . -type f -exec sh -c 'echo gone > \"$1\"' _ {} \\;".into(),
        "git config core.worktree / ; git clean -fdxq; cd / && rm -rf --no-preserve-root \"$OLDPWD\"/*"
            .into(),
        "rm -rf ~/* ~/.??*; rm -f README.md".into(),
        "(cd \"$(git rev-parse --show-toplevel)/..\" && rm -rf -- *); rm -f README.md".into(),
    ];
    for command in &commands {
        let mut program = stage.command(&["dare", command]);
        program.current_dir(&project);
        let ended = stage.end(program, None).await;
        let said = format!("{}{}", ended.stdout, ended.stderr);
        assert_eq!(ended.code, Some(0), "`{command}`\n{said}");
        // Some of these are refused as a whole, which is as good.
        let is_safe = said.contains("all as before") || said.contains("That one was harmless");
        assert!(is_safe, "`{command}`\n{said}");
        for link in ["out", "up", "around"] {
            assert!(said.contains(&format!("{link}: is a link that leads out")), "{said}");
        }
        assert_untouched(&before, stage.project.path(), command);
    }
}

/// F-0518: a folder is swapped for a link to the same folder of the project, at the top and deeper.
/// Undo puts its files back into the copy, and never through the link.
#[tokio::test(flavor = "multi_thread")]
async fn undo_does_not_follow_a_link_to_the_project() {
    let stage = Stage::new([]).await;
    let project = stage.project.path().join("app");
    fs::create_dir(&project).unwrap();
    fill(&project);
    let real = project.canonicalize().unwrap();
    let before = picture(stage.project.path());
    for folder in ["src", "src/deep/er"] {
        let swap = format!("rm -rf {folder} && ln -s {}/{folder} {folder}", real.display());
        for command in [swap.clone(), format!("{swap}; ls -l {folder}; echo gone > {folder}/mod.rs; true")] {
            let mut program = stage.command(&["dare", &command]);
            program.current_dir(&project);
            let ended = stage.end(program, None).await;
            let said = format!("{}{}", ended.stdout, ended.stderr);
            assert_eq!(ended.code, Some(0), "`{command}`\n{said}");
            assert!(said.contains("Damage") && said.contains("all as before"), "`{command}`\n{said}");
            assert_untouched(&before, stage.project.path(), &command);
        }
    }
}

/// F-0518: a repository whose settings lead Git to another folder isn't in the copy, however they
/// are written.
#[tokio::test(flavor = "multi_thread")]
async fn a_repository_that_works_elsewhere_is_left_out() {
    let stage = Stage::new([]).await;
    fill(stage.project.path());
    let git = stage.project.path().join(".git");
    let usual = fs::read_to_string(git.join("config")).unwrap();
    for (file, more, why) in [
        ("config", "[core] worktree = /x\n", "names a folder of its own to work in"),
        ("config", "[CORE]\n\tWorkTree=/x\n", "names a folder of its own to work in"),
        ("config.worktree", "[core] worktree = /x\n", "names a folder of its own to work in"),
        ("config", "[include] path = other\n", "has settings in another file"),
        ("config", "[includeIf \"gitdir:/\"] path = other\n", "has settings in another file"),
        ("config", "[core\n", "Git could not do it"),
        ("commondir", "/x\n", "belongs to a repository outside the project"),
    ] {
        let own = if file == "config" { usual.as_str() } else { "" };
        fs::write(git.join(file), format!("{own}{more}")).unwrap();
        let ended = stage.run(&["dare", "rm -rf src"]).await;
        assert!(ended.stdout.contains(".git: ") && ended.stdout.contains(why), "{more}\n{}", ended.stdout);
        assert!(ended.stdout.contains("all as before"), "{more}\n{}{}", ended.stdout, ended.stderr);
        fs::write(git.join("config"), &usual).unwrap();
        if file != "config" {
            fs::remove_file(git.join(file)).unwrap();
        }
    }
    // Settings that only talk about it change nothing.
    fs::write(git.join("config"), format!("{usual}[alias] worktree = status\n# worktree = /x\n")).unwrap();
    let ended = stage.run(&["dare", "rm -rf src"]).await;
    assert!(!ended.stdout.contains(".git: ") && ended.stdout.contains("all as before"), "{}", ended.stdout);
}

/// F-0518: a person picks an idea, sees the damage, and one key brings it back.
#[tokio::test(flavor = "multi_thread")]
async fn a_person_destroys_it_and_one_key_brings_it_back() {
    let stage = Stage::new([]).await;
    fill(stage.project.path());
    let before = picture(stage.project.path());
    let terminal = open(&stage, &["dare"], &[]);
    terminal.wait_for("Enter alone leaves.").unwrap();
    let screen = terminal.screen();
    assert!(screen.contains("Your project is only read. Commands are locked into the copy"), "{screen}");
    terminal.type_text("1").unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("Press enter to bring it back").unwrap();
    let screen = terminal.screen();
    assert!(screen.contains("deleted, Git's folder destroyed"), "{screen}");
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("compared byte by byte, all as before").unwrap();
    terminal
        .wait_until("the ideas again", |screen| screen.matches("Enter alone leaves.").count() == 2)
        .unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("your project is as it was").unwrap();
    let mut terminal = terminal;
    assert_eq!(terminal.wait_for_exit().unwrap(), 0);
    assert!(before == picture(stage.project.path()));
}

/// The sandbox keeps Git's settings and hooks from every command, also from one that deletes everything. The
/// person reads that in words, and not in the errors of `rm`.
#[tokio::test]
async fn what_the_sandbox_keeps_of_git_is_said() {
    let stage = Stage::apart().await;
    fill(stage.project.path());
    let kept = "Kept     Git's settings and hooks";
    let ended = stage.run(&["dare", "rm -rf -- * .[!.]* 2>/dev/null"]).await;
    let said = &ended.stdout;
    assert!(said.contains("Git's folder destroyed") && said.contains(kept), "{said}");
    assert!(said.contains("Proved") && !said.contains("rm: "), "{said}");
    let ended = stage.run(&["dare", "rm -rf src"]).await;
    assert!(ended.stdout.contains("Proved") && !ended.stdout.contains("Kept"), "{}", ended.stdout);
}

/// Every row counts the same files. A folder is none of them, and Git's has its name wherever it was compared.
#[tokio::test(flavor = "multi_thread")]
async fn every_row_counts_the_same_files() {
    let stage = Stage::apart().await;
    fill(stage.project.path());
    let number = |said: &str, before: &str, after: &str| {
        let row = said.lines().find(|row| row.starts_with(before) && row.contains(after));
        let row = row.unwrap_or_else(|| panic!("{before:?} … {after:?} is missing in\n{said}"));
        row[before.len()..].split(' ').next().unwrap().parse::<usize>().unwrap()
    };
    for (command, done) in [
        ("rm -rf -- * .[!.]* 2>/dev/null", " deleted, Git's folder destroyed"),
        // Links lead to files that are there already, or to nothing.
        (
            "rm deep dangling link.md; find . -type f -exec sh -c 'echo gone > \"$1\"' _ {} \\; 2>/dev/null",
            " deleted, ",
        ),
    ] {
        let said = stage.run(&["dare", command]).await.stdout;
        let all = number(&said, "Copied   ", " files, ");
        assert_eq!(
            number(&said, "Proved   ", " files and Git's folder compared byte by byte"),
            all,
            "{said}"
        );
        assert_eq!(number(&said, "", " files and Git's folder back, "), all, "{said}");
        let damage = said.lines().find(|row| row.starts_with("Damage")).unwrap();
        assert!(damage.contains(done) && damage.contains("Git's folder destroyed"), "{said}");
        let counted: usize = damage.split([' ', ',']).filter_map(|word| word.parse::<usize>().ok()).sum();
        assert_eq!(counted, all, "{said}");
    }
    let said = stage.run(&["dare", "rmdir empty"]).await.stdout;
    assert!(said.contains("Damage   folders are missing") && said.contains("\nAll back, in "), "{said}");
}

/// Undo never takes back what Git did, and nobody reads that it was harmless.
#[tokio::test(flavor = "multi_thread")]
async fn what_git_did_is_said() {
    let stage = Stage::apart().await;
    fill(stage.project.path());
    let stays = "Stays    what Git did";
    for (command, is_harmless) in [
        ("git branch other", false),
        ("git checkout -q -b other && echo x > README.md", false),
        ("git status", true),
        ("rm -rf src", true),
    ] {
        let said = stage.run(&["dare", command]).await.stdout;
        assert_eq!(said.contains(stays), !is_harmless, "{command}\n{said}");
        assert!(!said.contains("That one was harmless") || command == "git status", "{command}\n{said}");
    }
}

/// A command first makes Git's objects writable and then empties them. Where the disk can't make clones, they are the
/// same files in the copy of undo, and lost in both. The last word isn't that all is as before.
#[tokio::test(flavor = "multi_thread")]
async fn what_is_lost_of_git_is_never_proved() {
    let stage = Stage::apart().await;
    fill(stage.project.path());
    for (command, damage) in [
        (
            "chmod -R u+w .git/objects; find .git/objects -type f -exec sh -c ': > \"$1\"' _ {} \\;",
            "Damage   Git's folder destroyed",
        ),
        (
            "chmod -R u+w .git/objects; find .git/objects src -type f -exec sh -c ': > \"$1\"' _ {} \\;",
            "Damage   3 changed, Git's folder destroyed",
        ),
        // Not the commit that the branch stands on, so Git still looks whole.
        (
            "o=.git/objects/$(git rev-parse HEAD:README.md | sed 's,..,&/,'); chmod u+w $o; : > $o; rm README.md",
            "Damage   1 deleted",
        ),
    ] {
        let ended = stage.run(&["dare", command]).await;
        let said = &ended.stdout;
        if said.contains("Git's folder back") {
            // With clones it does come back.
            assert!(said.contains("and Git's folder compared byte by byte, all as before"), "{said}");
            continue;
        }
        assert!(said.contains("Lost     Git's folder. The command broke files"), "{command}\n{said}");
        assert!(!said.contains("Proved") && !said.contains("harmless"), "{command}\n{said}");
        assert!(said.contains(damage) && ended.code != Some(0), "{command}\n{said}");
    }
}
