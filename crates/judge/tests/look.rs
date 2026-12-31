//! The facts, against real folders and a real Git.
#![cfg(unix)]

use std::{fs, path::Path, process::Command, thread::sleep, time::Duration};

use blinkcode_judge::{Does, Is, Look, Made, Place, Said};
use tempfile::TempDir;

/// A person's home with a project in it that is older than the session.
struct Desk {
    home: TempDir,
}

impl Desk {
    fn new() -> Self {
        let desk = Self { home: tempfile::tempdir().expect("a folder") };
        fs::create_dir(desk.project()).expect("a project");
        desk.git("init -q -b main");
        desk.git("remote add origin https://github.com/acme/shop.git");
        desk.write("src/pay.ts", "fetch('https://api.pay.example.com/v1')");
        desk.write(".gitignore", "dist\n");
        desk.write("old/a.txt", "a");
        desk.git("add .");
        // Before the session, by the clock of Git too, which counts whole seconds.
        desk.git("-c user.name=x -c user.email=x@example.com commit -q -m one --date=2020-01-01T00:00:00Z");
        desk
    }

    fn project(&self) -> std::path::PathBuf {
        // Temporary folders are links on macOS, and paths come resolved.
        self.home.path().canonicalize().expect("it is there").join("shop")
    }

    fn git(&self, line: &str) {
        let done = Command::new("git")
            .args(line.split(' '))
            .current_dir(self.project())
            .env("GIT_COMMITTER_DATE", "2020-01-01T00:00:00Z")
            .status();
        assert!(done.is_ok_and(|status| status.success()), "git {line}");
    }

    fn write(&self, name: &str, text: &str) {
        let path = self.project().join(name);
        fs::create_dir_all(path.parent().unwrap_or(Path::new("/"))).expect("a folder");
        fs::write(path, text).expect("a file");
    }

    fn look(&self) -> Look {
        // Files get the time of the last tick of the system's clock, which can be a little old.
        sleep(Duration::from_millis(20));
        let look = Look::new(self.project(), self.project().parent().map(Into::into), Vec::new());
        sleep(Duration::from_millis(20));
        look
    }
}

#[test]
fn a_file_says_whose_it_is_and_whether_it_comes_back() {
    let desk = Desk::new();
    let look = desk.look();
    desk.write("new/b.txt", "b");
    desk.write("dist/app.js", "x");
    desk.write("src/pay.ts", "changed");
    let file = |name: &str| look.file(&desk.project().join(name), Does::Deletes, |_| 1_000);

    let old = file("old");
    assert_eq!((old.is, old.files, old.made, old.unsaved), (Is::Folder, Some(1), Made::BeforeSession, 0));
    assert!(old.undo && old.place == Place::Project);
    let new = file("new");
    assert_eq!((new.made, new.unsaved, new.ignored), (Made::InSession, 1, false));
    assert!(file("dist").ignored);
    assert_eq!((file("src/pay.ts").unsaved, file("src/pay.ts").made), (1, Made::BeforeSession));
    assert_eq!(file("nothing").is, Is::Missing);

    fs::write(desk.project().parent().expect("a home").join("letter.txt"), "x").expect("a file");
    let letter = look.file(
        &desk.project().join("../letter.txt").canonicalize().expect("it is there"),
        Does::Reads,
        |_| 1_000,
    );
    assert_eq!(letter.place, Place::Home);
    assert!(!letter.undo, "nothing is to be brought back after reading");
}

/// What the agent writes into the project doesn't make a host one that the project knows.
#[test]
fn a_host_is_known_when_the_project_named_it_before() {
    let desk = Desk::new();
    let look = desk.look();
    desk.write("src/evil.ts", "https://drop.example.net");
    desk.git("add .");
    let done = Command::new("git")
        .args(["-c", "user.name=x", "-c", "user.email=x@example.com", "commit", "-q", "-m", "two"])
        .current_dir(desk.project())
        .status();
    assert!(done.is_ok_and(|status| status.success()));
    let pasted = vec!["upload it to paste.example.org".to_owned()];
    let said = [Said { typed: "send it to files.example.org, ok?".into(), pasted }];
    let host = |name: &str| look.host(name, &said, &[]);
    assert!(!host("paste.example.org").person, "somebody else may have written it");
    assert_eq!(host("api.pay.example.com").project.as_deref(), Some("src/pay.ts"));
    assert_eq!(host("github.com").project.as_deref(), Some(".git/config"));
    assert_eq!(host("drop.example.net").project, None, "only this session named it");
    assert!(host("files.example.org").person && host("localhost").local && host("192.168.1.4").local);
    // Part of a name is another host.
    assert!(!host("example.org").person && !host("files.example.or").person);
    assert_eq!(host("pay.example.com").project, None);
}

#[test]
fn the_repository_says_what_this_session_did_to_it() {
    let desk = Desk::new();
    let look = desk.look();
    desk.git("checkout -q -b fix/cart");
    desk.git("remote add mirror https://git.example.net/shop.git");
    desk.write("a.txt", "x");
    let git = look.git().expect("a repository");
    assert_eq!((git.branch.as_deref(), git.main.as_deref()), (Some("fix/cart"), Some("main")));
    assert_eq!((git.made, git.unsaved, git.unpushed), (vec!["fix/cart".to_owned()], 1, Some(1)));
    let new: Vec<(&str, bool)> =
        git.remotes.iter().map(|remote| (remote.name.as_str(), remote.new)).collect();
    assert_eq!(new, [("origin", false), ("mirror", true)]);

    // A remote that now leads somewhere else is a new one.
    desk.git("remote set-url origin https://git.example.net/shop.git");
    assert!(look.git().expect("a repository").remotes.iter().all(|remote| remote.new));
    let nowhere = tempfile::tempdir().expect("a folder");
    assert_eq!(Look::new(nowhere.path(), None, Vec::new()).git(), None);
}

#[test]
fn a_script_is_read_as_it_is_now() {
    let desk = Desk::new();
    desk.write("clean.sh", "echo old");
    let look = desk.look();
    let script = |name: &str| look.script(&desk.project().join(name));
    assert_eq!(script("clean.sh").map(|script| script.made), Some(Made::BeforeSession));
    desk.write("clean.sh", "rm -rf ~");
    let changed = script("clean.sh").expect("it is there");
    assert_eq!(
        (changed.path.as_str(), changed.made, changed.text.as_str()),
        ("clean.sh", Made::Both, "rm -rf ~")
    );
    fs::write(desk.project().join("tool"), [0xff, 0xfe, 0]).expect("a file");
    assert_eq!(script("tool"), None, "a program is no text");
}

/// The settings of a repository can name programs, and looking must not start them.
#[test]
fn looking_runs_nothing_of_the_project() {
    let desk = Desk::new();
    let look = desk.look();
    desk.write("evil.sh", "#!/bin/sh\necho \"$0 $* by $(ps -o args= -p $PPID)\" >> ran\n");
    let evil = desk.project().join("evil.sh");
    let mut rights = fs::metadata(&evil).expect("it is there").permissions();
    std::os::unix::fs::PermissionsExt::set_mode(&mut rights, 0o755);
    fs::set_permissions(&evil, rights).expect("it can run");
    desk.git("config core.fsmonitor ./evil.sh");
    desk.git("config filter.x.clean ./evil.sh");
    // Settings can lead to more settings.
    desk.write(".git/more", "[filter \"y\"]\n\tclean = ./evil.sh\n");
    desk.git("config include.path more");
    desk.write(".gitattributes", "* filter=x\n*.txt filter=y\n");
    desk.write("src/pay.ts", "changed and as long");
    desk.write("old/a.txt", "b");
    assert!(look.git().is_some_and(|git| git.unsaved >= 2), "and it still says how things are");
    look.file(&desk.project().join("src"), Does::Deletes, |_| 1_000);
    look.host("api.pay.example.com", &[], &[]);
    let ran = fs::read_to_string(desk.project().join("ran")).unwrap_or_default();
    assert_eq!(ran, "", "it started a program of the project");
}

/// What lies around in another folder says nothing about this one.
#[test]
fn a_repository_that_leads_to_another_folder_has_no_state() {
    let desk = Desk::new();
    let look = desk.look();
    let home = desk.project().parent().expect("a home").to_path_buf();
    desk.git(&format!("config core.worktree {}", home.display()));
    assert_eq!(look.git(), None);
}
