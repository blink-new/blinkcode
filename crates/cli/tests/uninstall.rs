//! `blinkcode uninstall` with a real copy of the program and folders full of a person's things.
#![allow(clippy::unwrap_used)]

mod support;

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    time::Instant,
};

use blinkcode_testkit::{Key, Reply, Terminal, TerminalOptions};
use serde_json::json;
use tempfile::TempDir;

const EXE: &str = std::env::consts::EXE_SUFFIX;
const SHARED: &str = "[default]\napi_key = \"blnk_ak_1111111111111111one1\"\n";

struct Computer {
    home: TempDir,
    /// Whether `BLINKCODE_HOME` is the home folder itself, the most dangerous choice.
    own_home: bool,
}

impl Computer {
    fn new(own_home: bool) -> Self {
        let computer = Self { home: tempfile::tempdir().unwrap(), own_home };
        let (settings, data) = (computer.settings(), computer.data());
        for (path, text) in [
            (settings.join("settings.json"), "{}"),
            (settings.join("skills/mine/SKILL.md"), "# mine"),
            (settings.join("not-ours.txt"), "keep me"),
            (data.join("sessions/project/one.jsonl"), "{}"),
            (data.join("sessions/project/two.jsonl"), "{}"),
            (data.join("sessions/project/one.lock"), ""),
            (data.join("trusted/0a1b"), "a script"),
            (data.join("base/1-0/AGENTS.md"), "words"),
            (data.join("memory/user/MEMORY.md"), "a note"),
            (data.join("not-ours.txt"), "keep me"),
            (data.join("update/before-0.0.1"), "an old program"),
            (computer.home.path().join(".config/blink/config.toml"), SHARED),
            (computer.home.path().join("work/code.rs"), "keep me"),
        ] {
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        fs::create_dir_all(computer.program().parent().unwrap()).unwrap();
        fs::copy(env!("CARGO_BIN_EXE_blinkcode"), computer.program()).unwrap();
        computer
    }

    fn settings(&self) -> PathBuf {
        self.home.path().join(if self.own_home { "" } else { "own/config/blinkcode" })
    }

    fn data(&self) -> PathBuf {
        self.home.path().join(if self.own_home { "data" } else { "own/data/blinkcode" })
    }

    fn program(&self) -> PathBuf {
        self.home.path().join(format!("programs/blinkcode{EXE}"))
    }

    fn environment(&self) -> Vec<(String, String)> {
        let home = self.home.path().to_str().unwrap().to_owned();
        let mut all = vec![("HOME".to_owned(), home.clone()), ("USERPROFILE".into(), home.clone())];
        if self.own_home {
            all.push(("BLINKCODE_HOME".into(), home));
        } else {
            for name in ["XDG_CONFIG_HOME", "APPDATA"] {
                all.push((name.into(), format!("{home}/own/config")));
            }
            for name in ["XDG_DATA_HOME", "LOCALAPPDATA"] {
                all.push((name.into(), format!("{home}/own/data")));
            }
        }
        // Windows starts no other program without these.
        for name in ["SystemRoot", "ComSpec", "PATH", "TEMP"] {
            all.extend(std::env::var(name).map(|value| (name.to_owned(), value)));
        }
        all
    }

    fn run(&self, arguments: &[&str]) -> Output {
        let mut command = Command::new(self.program());
        command.arg("uninstall").args(arguments).current_dir(self.home.path());
        command.env_clear().envs(self.environment()).stdin(Stdio::null()).output().unwrap()
    }

    /// Every file under the home folder with its content.
    fn everything(&self) -> BTreeMap<PathBuf, Vec<u8>> {
        fn walk(folder: &Path, all: &mut BTreeMap<PathBuf, Vec<u8>>) {
            for entry in fs::read_dir(folder).unwrap().map(Result::unwrap) {
                if entry.file_type().unwrap().is_dir() {
                    walk(&entry.path(), all);
                } else {
                    all.insert(entry.path(), fs::read(entry.path()).unwrap_or_default());
                }
            }
        }
        let mut all = BTreeMap::new();
        walk(self.home.path(), &mut all);
        all
    }

    /// Windows deletes a program only once it has ended.
    fn program_goes(&self) {
        let folder = self.program().parent().unwrap().to_owned();
        let end = Instant::now() + blinkcode_testkit::HANGS;
        while fs::read_dir(&folder).unwrap().count() > 0 {
            assert!(
                Instant::now() < end,
                "still there: {:?}",
                fs::read_dir(&folder).unwrap().collect::<Vec<_>>()
            );
            std::thread::yield_now();
        }
    }
}

fn out(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).unwrap()
}

fn err(output: &Output) -> String {
    String::from_utf8(output.stderr.clone()).unwrap()
}

/// F-0079, STATE-137, OC-020, CC-962
#[test]
fn sessions_settings_and_the_shared_sign_in_stay_unless_asked() {
    for own_home in [false, true] {
        let computer = Computer::new(own_home);
        let before = computer.everything();
        for look in [&["--dry-run"][..], &["--dry-run", "--all"], &[], &["--all"]] {
            let shown = computer.run(look);
            assert!(shown.status.success(), "{}", err(&shown));
            assert_eq!(computer.everything(), before, "{look:?} without a yes changes nothing");
        }
        let shown = out(&computer.run(&["--dry-run"]));
        let (goes, stays) = shown.split_once("This stays:").unwrap();
        assert!(goes.contains("The program:") && goes.contains("Its version before:"), "{shown}");
        assert!(stays.contains("(2 sessions)") && stays.contains("settings.json"), "{shown}");
        assert!(stays.contains("config.toml") && stays.contains("/api-keys"), "{shown}");
        let shown = out(&computer.run(&["--dry-run", "--data"]));
        let (goes, stays) = shown.split_once("This stays:").unwrap();
        assert!(goes.contains("(2 sessions)") && stays.contains("settings.json"), "{shown}");

        let removed = computer.run(&["--yes"]);
        assert!(removed.status.success(), "{}", err(&removed));
        assert!(!computer.program().exists());
        computer.program_goes();
        let gone = [computer.program(), computer.data().join("update/before-0.0.1")];
        let expected: BTreeMap<_, _> = before.into_iter().filter(|(path, _)| !gone.contains(path)).collect();
        assert_eq!(computer.everything(), expected);
    }
}

/// STATE-137
#[test]
fn all_removes_what_is_ours_and_nothing_else() {
    for own_home in [false, true] {
        let computer = Computer::new(own_home);
        let removed = computer.run(&["--yes", "--all"]);
        assert!(removed.status.success(), "{}", err(&removed));
        computer.program_goes();
        let left: Vec<PathBuf> = computer.everything().into_keys().collect();
        let mut expected = vec![
            computer.home.path().join(".config/blink/config.toml"),
            computer.settings().join("not-ours.txt"),
            computer.data().join("not-ours.txt"),
            computer.home.path().join("work/code.rs"),
        ];
        expected.sort();
        assert_eq!(left, expected);
        assert_eq!(fs::read_to_string(&expected[0]).unwrap(), SHARED);
    }
}

#[test]
fn an_open_session_is_never_deleted() {
    let computer = Computer::new(false);
    let path = computer.data().join("sessions/project/one.lock");
    let lock = fs::File::options().write(true).open(path).unwrap();
    lock.lock().unwrap();
    let before = computer.everything().len();
    let refused = computer.run(&["--yes", "--all"]);
    assert_eq!(refused.status.code(), Some(1));
    assert_eq!(err(&refused), "A session is open. End it first. Nothing was removed.\n");
    assert_eq!(computer.everything().len(), before);
    // Windows takes its time with the lock of a file that is only closed.
    lock.unlock().unwrap();
    drop(lock);
    let removed = computer.run(&["--yes", "--data"]);
    assert!(removed.status.success(), "{}", err(&removed));
}

/// A session in the background would go on without its program, and nobody could stop it. What a killed one left
/// stands in nobody's way.
#[cfg(unix)]
#[test]
fn a_session_in_the_background_is_stopped_first() {
    let computer = Computer::new(false);
    let run = computer.data().join("run");
    fs::create_dir(&run).unwrap();
    let door = std::os::unix::net::UnixListener::bind(run.join("one")).unwrap();
    let refused = computer.run(&["--yes"]);
    assert_eq!(refused.status.code(), Some(1));
    assert!(err(&refused).contains("`blinkcode agents stop <id>` stops it"), "{}", err(&refused));
    assert!(computer.program().exists());
    drop(door);
    let removed = computer.run(&["--yes", "--data"]);
    assert!(removed.status.success() && !run.exists(), "{}", err(&removed));
}

/// STATE-138
#[test]
fn what_is_left_works_without_the_rest() {
    // Settings and data are gone, and the program is still there: it starts with its defaults.
    let computer = Computer::new(false);
    fs::remove_dir_all(computer.home.path().join("own")).unwrap();
    let mut command = Command::new(computer.program());
    command.args(["auth", "list"]).current_dir(computer.home.path()).env_clear().envs(computer.environment());
    let list = command.output().unwrap();
    assert!(list.status.success() && out(&list).contains("* default"), "{}", err(&list));

    // Broken settings don't keep anybody from getting rid of it.
    let computer = Computer::new(false);
    fs::write(computer.settings().join("settings.json"), "{ broken").unwrap();
    assert!(computer.run(&["--yes", "--all"]).status.success());
    computer.program_goes();
}

/// STATE-138
#[cfg(unix)]
#[test]
fn links_go_with_the_program_and_never_what_a_link_leads_to() {
    use std::os::unix::fs::symlink;
    let computer = Computer::new(false);
    let bin = computer.home.path().join("bin");
    fs::create_dir(&bin).unwrap();
    symlink(computer.program(), bin.join("blinkcode")).unwrap();
    let dotfiles = computer.home.path().join("dotfiles");
    fs::rename(computer.settings().join("skills"), &dotfiles).unwrap();
    symlink(&dotfiles, computer.settings().join("skills")).unwrap();

    let mut command = Command::new(bin.join("blinkcode"));
    command.args(["uninstall", "--yes", "--all"]).current_dir(computer.home.path());
    let removed = command.env_clear().envs(computer.environment()).env("PATH", &bin).output().unwrap();
    assert!(removed.status.success(), "{}", err(&removed));
    assert!(bin.join("blinkcode").symlink_metadata().is_err(), "a link that leads nowhere");
    assert!(computer.settings().join("skills").symlink_metadata().is_err());
    assert!(dotfiles.join("mine/SKILL.md").exists(), "the person's own folder stays");
}

/// STATE-132
#[cfg(unix)]
#[test]
fn a_folder_that_cannot_be_written_is_found_before_anything_goes() {
    use std::os::unix::fs::PermissionsExt;
    let computer = Computer::new(false);
    let folder = computer.program().parent().unwrap().to_owned();
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o555)).unwrap();
    if fs::write(folder.join("probe"), "").is_ok() {
        return; // The administrator may write everywhere.
    }
    let before = computer.everything();
    let refused = computer.run(&["--yes", "--all"]);
    let after = computer.everything();
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(refused.status.code(), Some(1));
    assert_eq!(after, before);
}

#[test]
fn a_copy_of_a_package_manager_is_left_to_it() {
    let computer = Computer::new(false);
    let program = computer.home.path().join(format!("lib/node_modules/x/bin/blinkcode{EXE}"));
    fs::create_dir_all(program.parent().unwrap()).unwrap();
    fs::copy(computer.program(), &program).unwrap();
    let run = |arguments: &[&str]| {
        let mut command = Command::new(&program);
        command.arg("uninstall").args(arguments).current_dir(computer.home.path());
        command.env_clear().envs(computer.environment()).stdin(Stdio::null()).output().unwrap()
    };
    assert!(out(&run(&["--yes"])).contains("npm uninstall -g"));
    let data = run(&["--yes", "--data"]);
    assert!(data.status.success(), "{}", err(&data));
    assert!(program.exists() && !computer.data().join("sessions").exists());
}

#[test]
fn a_person_is_asked_and_enter_is_a_no() {
    let computer = Computer::new(false);
    let start = || {
        Terminal::start(TerminalOptions {
            program: computer.program(),
            args: vec!["uninstall".into()],
            cwd: computer.home.path().into(),
            env: computer.environment(),
            rows: 40,
            cols: 200,
        })
        .unwrap()
    };
    let mut terminal = start();
    terminal.wait_for("Remove it? [y/N]").unwrap();
    terminal.press(Key::Enter).unwrap();
    assert_eq!(terminal.wait_for_exit().unwrap(), 0);
    assert!(computer.program().exists());
    let mut terminal = start();
    terminal.wait_for("Remove it? [y/N]").unwrap();
    terminal.type_text("y\r").unwrap();
    assert_eq!(terminal.wait_for_exit().unwrap(), 0, "{}", terminal.screen());
    terminal.wait_for("Blink Code is removed.").unwrap();
    computer.program_goes();
}

/// STATE-137: whoever adds a new file to our folders learns here that `uninstall` must know it.
#[tokio::test]
async fn nothing_of_ours_is_left_after_real_work() {
    let stage = support::Stage::new([]).await;
    let path = stage.write("a.txt", "one\n");
    let calls = [
        ("c1", "Read", json!({"file_path": path})),
        ("c2", "Write", json!({"file_path": path, "content": "x"})),
    ];
    stage.model.push(Reply::tool_calls(&calls));
    stage.model.push(Reply::tool_calls(&[("c3", "Bash", json!({"command": "echo done"}))]));
    stage.model.push(Reply::text("Done."));
    // A skill, whose use is counted.
    let skill = stage.home.path().join(".claude/skills/work");
    fs::create_dir_all(&skill).unwrap();
    fs::write(skill.join("SKILL.md"), "---\ndescription: How we work.\n---\nWell.\n").unwrap();
    let worked = stage.run(&["-p", "/work", "--permission-mode", "bypass"]).await;
    assert_eq!(worked.code, Some(0), "{}", worked.stderr);
    stage.has_openai_nowhere();
    let saved = stage.run_with_stdin(&["login", "openai", "--with-key", "--save-in-file"], "sk-one").await;
    assert_eq!(saved.code, Some(0), "{}", saved.stderr);
    let folder = stage.home.path().join("blinkcode");
    for name in ["data/sessions", "data/provider-keys.json", "data/skills-used.json"] {
        assert!(folder.join(name).exists(), "{name}");
    }

    // A copy, because the program removes itself.
    let program = stage.home.path().join(format!("programs/blinkcode{EXE}"));
    fs::create_dir(program.parent().unwrap()).unwrap();
    fs::copy(env!("CARGO_BIN_EXE_blinkcode"), &program).unwrap();
    let like = stage.command(&[]);
    let environment = like.as_std().get_envs().filter_map(|(name, value)| Some((name, value?)));
    let mut command = Command::new(&program);
    command.args(["uninstall", "--yes", "--all"]).current_dir(stage.project.path()).env_clear();
    let removed = command.envs(environment).stdin(Stdio::null()).output().unwrap();
    assert!(removed.status.success(), "{}", err(&removed));
    let left = |folder: &Path| -> Vec<_> {
        fs::read_dir(folder).into_iter().flatten().map(|entry| entry.unwrap().path()).collect()
    };
    assert!(!folder.exists(), "still there: {:?} {:?}", left(&folder), left(&folder.join("data")));
    assert_eq!(stage.read("a.txt"), "x", "the project is the person's");
}
