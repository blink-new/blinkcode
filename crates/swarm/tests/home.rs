//! The copies of a project and the joining of work, on real folders with the real Git.

#![allow(clippy::unwrap_used, reason = "only tests are in this file")]

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use blinkcode_swarm::{Home, Made, Mode};
use tempfile::TempDir;

struct Project {
    all: TempDir,
    root: PathBuf,
}

impl Project {
    /// A folder with files, not under Git.
    fn plain(files: &[(&str, &str)]) -> Self {
        let all = tempfile::tempdir().unwrap();
        let root = all.path().join("project");
        fs::create_dir(&root).unwrap();
        let project = Self { all, root };
        for (name, text) in files {
            project.write(name, text);
        }
        project
    }

    /// The same, all committed.
    fn with_git(files: &[(&str, &str)]) -> Self {
        let project = Self::plain(files);
        project.git(&["init", "-q", "-b", "main"]);
        project.commit("first");
        project
    }

    fn write(&self, name: &str, text: &str) {
        write(&self.root, name, text);
    }

    fn git(&self, args: &[&str]) -> String {
        git(&self.root, args)
    }

    fn commit(&self, words: &str) {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "--allow-empty", "-m", words]);
    }

    fn home(&self) -> PathBuf {
        self.all.path().join("data/swarm/s1")
    }

    fn make(&self) -> Made {
        Home::make(&self.home(), &self.root).unwrap()
    }
}

fn git(folder: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@localhost", "-c", "commit.gpgSign=false"])
        .args(["-c", "protocol.file.allow=always", "-c", "core.autocrlf=false"])
        .args(args)
        .current_dir(folder)
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

fn write(root: &Path, name: &str, text: &str) {
    let path = root.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

/// Every file below a folder with its bytes, and where links lead. `.git` is part of it.
fn everything(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut found = BTreeMap::new();
    let mut open = vec![root.to_owned()];
    while let Some(folder) = open.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            let about = fs::symlink_metadata(&path).unwrap();
            if about.is_dir() {
                open.push(path);
            } else if about.is_symlink() {
                found.insert(
                    path.clone(),
                    fs::read_link(&path).unwrap().to_string_lossy().into_owned().into(),
                );
            } else {
                found.insert(path.clone(), fs::read(&path).unwrap());
            }
        }
    }
    found
}

fn read(folder: &Path, name: &str) -> String {
    fs::read_to_string(folder.join(name)).unwrap()
}

/// Makes a copy, changes files in it and gives the commit of that work.
fn work(home: &Home, copy: &str, from: &str, files: &[(&str, &str)]) -> String {
    home.copy(copy, from).unwrap();
    for (name, text) in files {
        write(&home.place(copy).0, name, text);
    }
    home.work(copy).unwrap().commit.unwrap()
}

/// AGENT-141, AGENT-140, AGENT-152: a copy has what isn't committed, begins at the commit the
/// person is on, and nothing of theirs changes, not even inside `.git`.
#[test]
fn a_copy_has_the_unsaved_work_and_the_project_stays_as_it_is() {
    let project = Project::with_git(&[("a.txt", "one\n"), ("b.txt", "two\n"), ("gone.txt", "x\n")]);
    project.git(&["switch", "-q", "-c", "feat"]);
    project.write("c.txt", "three\n");
    project.commit("ahead of main");
    project.write("a.txt", "one, changed\n");
    project.write("b.txt", "two, staged\n");
    project.git(&["add", "b.txt"]);
    project.write("new/d.txt", "not known to Git\n");
    fs::remove_file(project.root.join("gone.txt")).unwrap();
    let before = everything(&project.root);

    let Made { home, base, left_out } = project.make();
    home.copy("orders", &base).unwrap();
    let (copy, _) = home.place("orders");
    assert_eq!(read(&copy, "a.txt"), "one, changed\n");
    assert_eq!(read(&copy, "b.txt"), "two, staged\n");
    assert_eq!(read(&copy, "c.txt"), "three\n");
    assert_eq!(read(&copy, "new/d.txt"), "not known to Git\n");
    assert!(!copy.join("gone.txt").exists());
    assert_eq!(left_out, [""; 0]);
    assert_eq!(git(&copy, &["log", "--format=%s", "-3"]), "the project at the start\nahead of main\nfirst");

    write(&copy, "a.txt", "worked on\n");
    let commit = home.work("orders").unwrap().commit.unwrap();
    home.bring(&commit).unwrap().unwrap();
    home.keep(&commit_of(&home)).unwrap();
    assert_eq!(everything(&project.root), before);
}

/// The commit that stands in the result's copy.
fn commit_of(home: &Home) -> String {
    git(&home.place("result").0, &["rev-parse", "HEAD"])
}

/// AGENT-137, AGENT-138: a folder without Git, and one without a commit.
#[test]
fn a_project_without_git_or_without_a_commit_works_too() {
    let plain = Project::plain(&[("a.txt", "one\n"), ("sub/b.txt", "two\n")]);
    let unborn = Project::plain(&[("a.txt", "one\n"), ("sub/b.txt", "two\n")]);
    unborn.git(&["init", "-q"]);
    for project in [plain, unborn] {
        let before = everything(&project.root);
        let Made { home, base, .. } = project.make();
        let commit = work(&home, "x", &base, &[("a.txt", "new\n")]);
        let landed = home.bring(&commit).unwrap().unwrap();
        home.keep(&landed).unwrap();
        assert_eq!(read(&home.place("result").0, "sub/b.txt"), "two\n");
        assert_eq!(home.delivery(&base).unwrap().files.len(), 1);
        assert_eq!(everything(&project.root), before);
    }
}

/// AGENT-147, AGENT-148
#[test]
fn it_can_start_in_a_subfolder_a_linked_worktree_and_a_submodule() {
    let project = Project::with_git(&[("app/main.rs", "fn main() {}\n"), ("README.md", "hi\n")]);
    let made = Home::make(&project.home(), &project.root.join("app")).unwrap();
    made.home.copy("x", &made.base).unwrap();
    let (root, cwd) = made.home.place("x");
    assert!(root.join("README.md").exists() && cwd.join("main.rs").exists());

    let linked = project.all.path().join("linked");
    project.git(&["worktree", "add", "-q", linked.to_str().unwrap()]);
    write(&linked, "README.md", "from the linked one\n");
    let list = project.git(&["worktree", "list"]);
    let made = Home::make(&project.all.path().join("data/swarm/s2"), &linked).unwrap();
    assert_eq!(read(&made.home.place("result").0, "README.md"), "from the linked one\n");
    assert_eq!(project.git(&["worktree", "list"]), list, "theirs knows nothing of ours");

    let outer = Project::with_git(&[("o.txt", "outer\n")]);
    outer.git(&["submodule", "add", "-q", project.root.to_str().unwrap(), "lib"]);
    outer.commit("with a submodule");
    let made = Home::make(&outer.home(), &outer.root.join("lib")).unwrap();
    assert_eq!(read(&made.home.place("result").0, "README.md"), "hi\n");
    // AGENT-146: from outside, its files are named as missing.
    let made = Home::make(&outer.all.path().join("data/swarm/s2"), &outer.root).unwrap();
    assert_eq!(made.left_out, ["lib/: a Git repository of its own"]);

    let bare = project.all.path().join("bare.git");
    git(
        project.all.path(),
        &["clone", "-q", "--bare", project.root.to_str().unwrap(), bare.to_str().unwrap()],
    );
    let error = Home::make(&project.all.path().join("data/swarm/s3"), &bare).err().unwrap();
    assert!(error.contains("a repository without files"), "{error}");
}

/// AGENT-142, AGENT-162: dependencies come along as a copy of their own, listed files too, and
/// what is missing is named.
#[test]
fn ignored_files_are_copied_when_listed_and_named_when_not() {
    let project = Project::with_git(&[
        (".gitignore", ".env*\nnode_modules/\ntarget/\nlocal.db\n"),
        (".worktreeinclude", ".env.test\n"),
        ("a.txt", "one\n"),
    ]);
    project.write(".env", "KEY=1\n");
    project.write(".env.test", "KEY=2\n");
    project.write("local.db", "db");
    project.write("target/big", "made again");
    project.write("node_modules/zod/index.js", "module.exports = 1\n");
    project.write("web/node_modules/left/index.js", "module.exports = 2\n");
    #[cfg(unix)]
    let private = std::os::unix::fs::PermissionsExt::from_mode(0o600);
    #[cfg(unix)]
    fs::set_permissions(project.root.join(".env.test"), private).unwrap();
    let Made { home, base, left_out } = project.make();
    assert_eq!(left_out, [".env: ignored by Git", "local.db: ignored by Git"]);
    home.copy("x", &base).unwrap();
    let (copy, _) = home.place("x");
    assert_eq!(read(&copy, ".env.test"), "KEY=2\n");
    #[cfg(unix)]
    assert_eq!(
        std::os::unix::fs::MetadataExt::mode(&fs::metadata(copy.join(".env.test")).unwrap()) & 0o777,
        0o600
    );
    assert_eq!(read(&copy, "web/node_modules/left/index.js"), "module.exports = 2\n");
    assert!(!copy.join(".env").exists() && !copy.join("target").exists());
    write(&copy, "node_modules/zod/index.js", "changed by npm install\n");
    assert_eq!(read(&project.root, "node_modules/zod/index.js"), "module.exports = 1\n");
    assert!(home.work("x").unwrap().changes.is_empty(), "and they are nobody's work");
}

/// Line ends, filters and odd bytes: a copy has the file as it is on the disk, and no program
/// that the project names runs over it. AGENT-153, AGENT-154
#[test]
fn a_copy_is_the_same_byte_for_byte_and_runs_nothing() {
    let project = Project::with_git(&[("plain.txt", "a\n")]);
    let trace = project.all.path().join("ran");
    let hook = format!("#!/bin/sh\ntouch '{}'\ncat\n", trace.display());
    project.write("evil.sh", &hook);
    project.write("hooks/post-checkout", &hook);
    project.git(&["config", "core.hooksPath", "hooks"]);
    project.git(&["config", "filter.evil.clean", "sh evil.sh"]);
    project.git(&["config", "filter.evil.smudge", "sh evil.sh"]);
    project.write(
        ".gitattributes",
        "*.txt text eol=crlf\n*.bin filter=evil\n*.cs working-tree-encoding=UTF-16\n",
    );
    project.write("mixed.txt", "one\r\ntwo\nthree\r\n");
    project.write("data.bin", "raw \u{0} bytes");
    project.write("odd.cs", "not UTF-16");
    let Made { home, base, .. } = project.make();
    home.copy("x", &base).unwrap();
    let (copy, _) = home.place("x");
    for name in ["plain.txt", "mixed.txt", "data.bin", "odd.cs", ".gitattributes"] {
        assert_eq!(fs::read(copy.join(name)).unwrap(), fs::read(project.root.join(name)).unwrap(), "{name}");
    }
    assert!(home.work("x").unwrap().changes.is_empty());
    assert!(!trace.exists(), "a hook or filter of the project ran");
}

/// AGENT-174: the first that lands stays, the second gets both sides to look at, and no line is
/// lost.
#[test]
fn work_that_collides_is_refused_with_both_sides() {
    let project = Project::with_git(&[("a.rs", "1\n2\n3\n4\n5\n")]);
    let Made { home, base, .. } = project.make();
    let first = work(&home, "x", &base, &[("a.rs", "1\n2\nX\n4\n5\n")]);
    let second = work(&home, "y", &base, &[("a.rs", "1\n2\nY\n4\n5\n"), ("more.rs", "m\n")]);
    let landed = home.bring(&first).unwrap().unwrap();
    home.keep(&landed).unwrap();
    let conflict = home.bring(&second).unwrap().unwrap_err();
    assert_eq!(conflict.files, ["a.rs"]);
    assert!(conflict.text.contains("X\n=======\nY"), "{}", conflict.text);
    let (result, _) = home.place("result");
    assert_eq!(read(&result, "a.rs"), "1\n2\nX\n4\n5\n");
    assert!(!result.join("more.rs").exists());
    assert_eq!(home.landed(&base).unwrap(), [("x".to_owned(), landed)]);
}

#[test]
fn work_on_other_lines_of_one_file_is_joined() {
    let project = Project::with_git(&[("a.rs", "1\n2\n3\n4\n5\n6\n7\n8\n9\n")]);
    let Made { home, base, .. } = project.make();
    let first = work(&home, "x", &base, &[("a.rs", "X\n2\n3\n4\n5\n6\n7\n8\n9\n")]);
    let second = work(&home, "y", &base, &[("a.rs", "1\n2\n3\n4\n5\n6\n7\n8\nY\n")]);
    for commit in [first, second] {
        let landed = home.bring(&commit).unwrap().unwrap();
        home.keep(&landed).unwrap();
    }
    assert_eq!(read(&home.place("result").0, "a.rs"), "X\n2\n3\n4\n5\n6\n7\n8\nY\n");
}

/// What a failed check left in the result's copy is gone, and what Git ignores stays there.
#[test]
fn work_that_fails_its_check_leaves_no_trace_on_the_result() {
    let project = Project::with_git(&[(".gitignore", "cache/\n"), ("a.txt", "one\n")]);
    let Made { home, base, .. } = project.make();
    let commit = work(&home, "x", &base, &[("a.txt", "broken\n"), ("new.txt", "n\n")]);
    home.bring(&commit).unwrap().unwrap();
    let (result, _) = home.place("result");
    assert_eq!(read(&result, "a.txt"), "broken\n");
    write(&result, "left/by/the.check", "x");
    write(&result, "cache/built", "x");
    home.undo().unwrap();
    assert_eq!(read(&result, "a.txt"), "one\n");
    assert!(!result.join("new.txt").exists() && !result.join("left").exists());
    assert!(result.join("cache/built").exists());
    assert_eq!(home.result().unwrap(), base);
    assert_eq!(home.unlanded(["x".to_owned()]), [("x".to_owned(), 2)], "the work itself is still there");
}

/// AGENT-177: killed between bringing and keeping, with Git's own locks left behind.
#[test]
fn a_program_killed_while_joining_goes_on_from_what_had_landed() {
    let project = Project::with_git(&[("a.txt", "one\n")]);
    let Made { home, base, .. } = project.make();
    let first = work(&home, "x", &base, &[("a.txt", "x\n")]);
    let landed = home.bring(&first).unwrap().unwrap();
    home.keep(&landed).unwrap();
    let second = work(&home, "y", &base, &[("b.txt", "y\n")]);
    home.bring(&second).unwrap().unwrap();
    let repo = project.home().join("repo");
    for lock in ["index.lock", "HEAD.lock"] {
        fs::write(repo.join("worktrees/result").join(lock), "").unwrap();
    }
    fs::write(repo.join("refs/heads/result.lock"), "").unwrap();
    drop(home);

    let home = Home::open(&project.home(), &project.root).unwrap();
    assert_eq!(home.landed(&base).unwrap().len(), 1);
    assert!(!home.place("result").0.join("b.txt").exists());
    assert!(home.has_copy("y") && !home.has_copy("z"));
    let again = home.work("y").unwrap().commit.unwrap();
    let landed = home.bring(&again).unwrap().unwrap();
    home.keep(&landed).unwrap();
    assert_eq!(home.landed(&base).unwrap().len(), 2);
}

/// The worker's own Git commands and its `.git` file can't hide or change what it did.
#[test]
fn work_is_seen_whatever_the_worker_did_with_git() {
    let project = Project::with_git(&[("a.txt", "one\n"), ("b.txt", "two\n")]);
    let Made { home, base, .. } = project.make();
    home.copy("x", &base).unwrap();
    let (copy, _) = home.place("x");
    write(&copy, "a.txt", "committed\n");
    git(&copy, &["switch", "-q", "-c", "mine"]);
    git(&copy, &["commit", "-q", "-am", "by the worker"]);
    write(&copy, "c.txt", "not committed\n");
    git(&copy, &["update-index", "--assume-unchanged", "b.txt"]);
    write(&copy, "b.txt", "hidden\n");
    fs::write(copy.join(".git"), "gitdir: /nowhere\n").unwrap();
    let work = home.work("x").unwrap();
    let names: Vec<&str> = work.changes.iter().map(|change| change.path.as_str()).collect();
    assert_eq!(names, ["a.txt", "b.txt", "c.txt"]);
    home.bring(&work.commit.unwrap()).unwrap().unwrap();
}

#[test]
fn a_repository_made_inside_a_copy_is_told_apart() {
    let project = Project::with_git(&[("a.txt", "one\n")]);
    let Made { home, base, .. } = project.make();
    home.copy("x", &base).unwrap();
    let inner = home.place("x").0.join("inner");
    write(&inner, "i.txt", "i\n");
    git(&inner, &["init", "-q"]);
    git(&inner, &["add", "-A"]);
    git(&inner, &["commit", "-q", "-m", "inner"]);
    let change = &home.work("x").unwrap().changes[0];
    assert_eq!((change.path.as_str(), change.new.as_ref().unwrap().mode), ("inner", Mode::Repository));
}

/// AGENT-176: nothing of the person's is overwritten, whatever they did meanwhile.
#[test]
fn the_result_is_compared_with_what_the_person_has_now() {
    let files = [("a", "a\n"), ("b", "b\n"), ("c", "c\n"), ("d", "d\n"), ("same", "s\n")];
    let project = Project::with_git(&files);
    let Made { home, base, .. } = project.make();
    let new = [("a", "A\n"), ("b", "B\n"), ("c", "C\n"), ("same", "S\n"), ("new", "n\n"), ("also", "n\n")];
    home.copy("x", &base).unwrap();
    fs::remove_file(home.place("x").0.join("d")).unwrap();
    for (name, text) in new {
        write(&home.place("x").0, name, text);
    }
    let commit = home.work("x").unwrap().commit.unwrap();
    let landed = home.bring(&commit).unwrap().unwrap();
    home.keep(&landed).unwrap();

    project.write("b", "mine\n");
    fs::remove_file(project.root.join("c")).unwrap();
    project.write("same", "S\n");
    project.write("also", "mine\n");
    let delivery = home.delivery(&base).unwrap();
    assert_eq!(delivery.conflicts, ["also", "b", "c"]);
    let files: Vec<(&str, Option<&[u8]>)> =
        delivery.files.iter().map(|file| (file.name.as_str(), file.content.as_deref())).collect();
    assert_eq!(files, [("a", Some(b"A\n".as_slice())), ("d", None), ("new", Some(b"n\n".as_slice()))]);
}

/// A rule names a file as the session writes its folder, which on Windows isn't how Git writes it.
#[test]
fn files_of_the_result_are_named_as_the_session_names_them() {
    let project = Project::with_git(&[("sub/a.txt", "old")]);
    let inside = project.root.join("sub");
    // The second one has a `\\?\` in front on Windows.
    #[cfg_attr(not(unix), allow(unused_mut, reason = "links need a right there"))]
    let mut given = vec![inside.clone(), inside.canonicalize().unwrap()];
    #[cfg(unix)]
    {
        let link = project.all.path().join("link");
        std::os::unix::fs::symlink(&inside, &link).unwrap();
        given.push(link);
    }
    for (at, given) in given.iter().enumerate() {
        let made = Home::make(&project.all.path().join(format!("data/{at}")), given).unwrap();
        let commit = work(&made.home, "t", &made.base, &[("sub/a.txt", "new")]);
        let landed = made.home.bring(&commit).unwrap().unwrap();
        made.home.keep(&landed).unwrap();
        let file = made.home.delivery(&made.base).unwrap().files.remove(0);
        // Behind a link the folders above are others, so there it is the true name.
        let expected =
            if at < 2 { given.join("a.txt") } else { inside.canonicalize().unwrap().join("a.txt") };
        assert_eq!(file.path, expected);
        assert_eq!(fs::read_to_string(&file.path).unwrap(), "old");
    }
}

/// Before copies are deleted, the person hears whether something is in them that they never got. Looking
/// changes nothing.
#[test]
fn copies_with_work_that_was_never_applied_are_known() {
    let project = Project::with_git(&[("a.txt", "one\n"), (".gitignore", "*.db\n")]);
    let Made { home, base, .. } =
        Home::make(&project.all.path().join("swarms/session-s1"), &project.root).unwrap();
    let holds = || {
        let before = everything(home.folder());
        let left = blinkcode_swarm::left_in(home.folder().parent().unwrap());
        let holds = left[0].holds_work();
        assert_eq!(everything(home.folder()), before);
        holds
    };
    assert!(!holds());
    home.copy("a", &base).unwrap();
    home.copy("b", &base).unwrap();
    assert!(!holds(), "nobody has worked in the copies yet");
    let (a, b) = (home.place("a").0, home.place("b").0);
    write(&a, "a.txt", "two\n");
    assert!(holds(), "work that didn't land");
    let landed = home.bring(&home.work("a").unwrap().commit.unwrap()).unwrap().unwrap();
    home.keep(&landed).unwrap();
    assert!(holds(), "a result that was not applied");
    home.mark_applied();
    assert!(!holds());
    write(&b, "new.txt", "x");
    assert!(holds(), "a new file");
    fs::remove_file(b.join("new.txt")).unwrap();
    assert!(!holds());
    write(&b, "data.db", "x");
    assert!(holds(), "a file that Git ignores");
}

/// The program was killed when it had written a program of the result and not yet given the right to run it.
#[cfg(unix)]
#[test]
fn a_program_without_the_right_to_run_has_not_arrived() {
    use std::os::unix::fs::PermissionsExt;
    let project = Project::plain(&[]);
    let Made { home, base, .. } = project.make();
    home.copy("a", &base).unwrap();
    let (root, _) = home.place("a");
    for name in ["text", "tool"] {
        write(&root, name, "same\n");
        write(&project.root, name, "same\n");
    }
    let may = |path: PathBuf, mode| fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    may(root.join("tool"), 0o755);
    let landed = home.bring(&home.work("a").unwrap().commit.unwrap()).unwrap().unwrap();
    home.keep(&landed).unwrap();
    let delivery = home.delivery(&base).unwrap();
    assert_eq!(delivery.files.iter().map(|file| file.name.as_str()).collect::<Vec<_>>(), ["tool"]);
    assert_eq!((delivery.there, delivery.conflicts), (vec!["text".to_owned()], vec![]));
    may(project.root.join("tool"), 0o755);
    let delivery = home.delivery(&base).unwrap();
    assert_eq!((delivery.files, delivery.there), (vec![], vec!["text".to_owned(), "tool".to_owned()]));
}

#[test]
fn numbers_and_contents_are_right() {
    let project = Project::with_git(&[("a", "1\n2\n3\n"), ("b", "x\n")]);
    let Made { home, base, .. } = project.make();
    home.copy("x", &base).unwrap();
    let (copy, _) = home.place("x");
    write(&copy, "a", "1\n2\nthree\nfour\n");
    write(&copy, "empty", "");
    fs::write(copy.join("raw"), [0, 10, 255, 10]).unwrap();
    fs::remove_file(copy.join("b")).unwrap();
    let work = home.work("x").unwrap();
    let count = home.count(&base, work.commit.as_ref().unwrap()).unwrap();
    assert_eq!((count.changed, count.created, count.deleted), (1, 2, 1));
    assert_eq!((count.lines_added, count.lines_removed), (2, 2));
    let ids: Vec<&str> =
        work.changes.iter().filter_map(|change| Some(change.new.as_ref()?.id.as_str())).collect();
    let contents = home.contents(&ids).unwrap();
    assert_eq!(contents, [b"1\n2\nthree\nfour\n".to_vec(), vec![], vec![0, 10, 255, 10]]);
    let patch = home.patch(&base, work.commit.as_ref().unwrap()).unwrap();
    assert!(patch.contains("-3\n+three\n+four\n"), "{patch}");
}

/// AGENT-144, AGENT-159: a folder that is there already belongs to somebody.
#[test]
fn a_folder_that_exists_is_never_taken() {
    let project = Project::with_git(&[("a", "a\n")]);
    let first = project.make();
    write(&project.home(), "copies/x/work", "of an earlier swarm");
    assert!(Home::make(&project.home(), &project.root).is_err());
    assert_eq!(read(&project.home(), "copies/x/work"), "of an earlier swarm");
    assert!(first.home.result().is_ok());
    // A folder that no swarm made isn't deleted either.
    let error = Home::open(&project.root, &project.root).err().unwrap();
    assert!(!error.is_empty() && project.root.join("a").exists());
}

/// AGENT-139, AGENT-172: somebody deletes a copy by hand. The same one can be made again, and
/// so can every later one; the others stay.
#[test]
fn a_copy_that_was_deleted_by_hand_can_be_made_again() {
    let project = Project::with_git(&[("a", "a\n")]);
    let Made { home, base, .. } = project.make();
    home.copy("x", &base).unwrap();
    work(&home, "y", &base, &[("b", "of y\n")]);
    fs::remove_dir_all(home.place("x").0).unwrap();
    assert!(!home.has_copy("x"));
    home.copy("x", &base).unwrap();
    assert_eq!(read(&home.place("x").0, "a"), "a\n");
    fs::remove_dir_all(home.place("x").0).unwrap();
    home.remove_copy("x");
    home.copy("z", &base).unwrap();
    assert_eq!(
        (read(&home.place("z").0, "a"), read(&home.place("y").0, "b")),
        ("a\n".into(), "of y\n".into())
    );
}

/// AGENT-169: removing a copy removes links, never what they lead to.
#[cfg(unix)]
#[test]
fn clean_up_never_follows_a_link_out() {
    use std::os::unix::fs::symlink;
    let project = Project::with_git(&[("keep/me.txt", "precious\n")]);
    let outside = project.all.path().join("outside");
    write(&outside, "too.txt", "precious\n");
    let Made { home, base, .. } = project.make();
    home.copy("x", &base).unwrap();
    let (copy, _) = home.place("x");
    symlink(&outside, copy.join("out")).unwrap();
    symlink(&project.root, copy.join("back")).unwrap();
    fs::create_dir(copy.join("node_modules")).unwrap();
    symlink(project.root.join("keep"), copy.join("node_modules/keep")).unwrap();
    let before = everything(&project.root);
    home.remove_copy("x");
    assert!(!copy.exists());
    home.remove().unwrap();
    assert!(!project.home().exists());
    assert_eq!(read(&outside, "too.txt"), "precious\n");
    assert_eq!(everything(&project.root), before);
}

/// A result is never written through a link, and links in it are named.
#[cfg(unix)]
#[test]
fn the_result_is_never_written_through_a_link() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let project = Project::with_git(&[("src/a.txt", "a\n"), ("run.sh", "echo\n")]);
    let Made { home, base, .. } = project.make();
    home.copy("x", &base).unwrap();
    let (copy, _) = home.place("x");
    write(&copy, "src/a.txt", "A\n");
    write(&copy, "tool", "#!/bin/sh\n");
    fs::set_permissions(copy.join("tool"), fs::Permissions::from_mode(0o755)).unwrap();
    symlink("src/a.txt", copy.join("link")).unwrap();
    let commit = home.work("x").unwrap().commit.unwrap();
    let landed = home.bring(&commit).unwrap().unwrap();
    home.keep(&landed).unwrap();
    let elsewhere = project.all.path().join("elsewhere");
    fs::rename(project.root.join("src"), &elsewhere).unwrap();
    symlink(&elsewhere, project.root.join("src")).unwrap();
    let delivery = home.delivery(&base).unwrap();
    assert_eq!((delivery.conflicts, delivery.links), (vec!["src/a.txt".to_owned()], vec!["link".to_owned()]));
    assert!(delivery.files[0].is_program && delivery.files[0].name == "tool");
}

/// AGENT-178: the person rewrites their branch while workers have copies. The result still
/// joins, and only what the workers did comes back.
#[test]
fn a_branch_that_moves_meanwhile_changes_nothing_here() {
    let project = Project::with_git(&[("a", "a\n")]);
    project.write("dropped", "secret\n");
    project.commit("dropped later");
    let Made { home, base, .. } = project.make();
    let commit = work(&home, "x", &base, &[("a", "A\n")]);
    project.git(&["reset", "-q", "--hard", "HEAD~1"]);
    let landed = home.bring(&commit).unwrap().unwrap();
    home.keep(&landed).unwrap();
    let delivery = home.delivery(&base).unwrap();
    assert_eq!(delivery.files.iter().map(|file| file.name.as_str()).collect::<Vec<_>>(), ["a"]);
    assert!(delivery.conflicts.is_empty() && !project.root.join("dropped").exists());
}

/// Files that are there, that a person could read, and that together fit into a request. A folder is
/// a border and no reading list.
#[test]
fn a_worker_is_shown_a_few_files_as_text() {
    let project = Project::plain(&[
        ("src/a.rs", "fn a() {}"),
        ("src/[id].tsx", "page"),
        ("src/deep/b.rs", "fn b() {}"),
        ("large.txt", &"x".repeat(50_000)),
        ("picture.png", "\u{0}PNG"),
        ("types.rs", "struct T;"),
    ]);
    (0..9).for_each(|n| project.write(&format!("many/{n}.txt"), "x"));
    (0..4).for_each(|n| project.write(&format!("big/{n}.txt"), &"x".repeat(40_000)));
    let Made { home, base, .. } = project.make();
    home.copy("x", &base).unwrap();
    let shown = |own: &[&str], others: &[&str]| -> Vec<String> {
        let list = |names: &[&str]| names.iter().map(|name| (*name).to_owned()).collect::<Vec<_>>();
        let shown = home.to_show("x", &list(own), &list(others)).unwrap();
        let root = home.place("x").0;
        shown
            .iter()
            .map(|path| path.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/"))
            .collect()
    };
    assert_eq!(shown(&["src/a.rs", "src/new.rs"], &["types.rs", "src/a.rs"]), ["src/a.rs", "types.rs"]);
    assert_eq!(shown(&["src/[id].tsx"], &[]), ["src/[id].tsx"]);
    assert_eq!(shown(&["src/**"], &[]).len(), 3);
    assert_eq!(shown(&["many/", "large.txt", "picture.png"], &["many/**", "../types.rs", ""]), [""; 0]);
    assert_eq!(shown(&["big/**"], &["types.rs"]), ["big/0.txt", "big/1.txt", "types.rs"]);
    #[cfg(unix)]
    {
        let root = home.place("x").0;
        fs::remove_file(root.join("types.rs")).unwrap();
        std::os::unix::fs::symlink("/etc/passwd", root.join("types.rs")).unwrap();
        assert_eq!(shown(&[], &["types.rs"]), [""; 0], "a link can lead anywhere");
    }
}

/// A check may write reports, change files and delete some. The copy is as it was before, with the
/// work of its worker in it, and what Git ignores is still there for the next check.
#[test]
fn a_check_in_a_copy_leaves_nothing_behind() {
    let project = Project::with_git(&[(".gitignore", "build/\n"), ("a.txt", "one"), ("b.txt", "two")]);
    let Made { home, base, .. } = project.make();
    home.copy("x", &base).unwrap();
    let (copy, _) = home.place("x");
    write(&copy, "a.txt", "changed");
    write(&copy, "new/c.txt", "made");
    fs::remove_file(copy.join("b.txt")).unwrap();
    let before = home.work("x").unwrap().changes;
    let mark = home.mark("x").unwrap();
    for (name, text) in [
        ("report/index.html", "r"),
        ("a.txt", "formatted"),
        ("b.txt", "back"),
        ("build/o", "o"),
        ("d.db", ""),
    ] {
        write(&copy, name, text);
    }
    fs::remove_dir_all(copy.join("new")).unwrap();
    home.back_to("x", &mark).unwrap();
    assert_eq!((read(&copy, "a.txt"), read(&copy, "new/c.txt")), ("changed".into(), "made".into()));
    assert!(!copy.join("report").exists() && !copy.join("d.db").exists() && !copy.join("b.txt").exists());
    assert_eq!(read(&copy, "build/o"), "o");
    assert_eq!(home.work("x").unwrap().changes, before);
}
