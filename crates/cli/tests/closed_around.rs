//! What somebody closes around a project that lies in it: the home folder, or all that is outside.
#![cfg(any(target_os = "linux", target_os = "macos"))]
#![allow(clippy::unwrap_used, reason = "a test that can't start its program should fail")]

mod support;

use std::path::PathBuf;

use serde_json::{Value, json};
use support::{calls::*, *};

/// A home folder with a project in it, and what else people have there.
struct Home {
    stage: Stage,
    project: PathBuf,
}

impl Home {
    async fn new() -> Self {
        let stage = Stage::apart().await;
        let home = Self { project: stage.home.path().join("work/shop"), stage };
        for (name, text) in [
            ("work/shop/a.txt", "alder"),
            ("work/shop/shut/s.txt", "maple-in-project"),
            ("notes.txt", "maple-in-home"),
            ("other/o.txt", "maple-in-other"),
            ("tools/t.txt", "birch"),
            (".gitconfig", "[user]\n\tname = Ada\n[include]\n\tpath = ~/git/mail\n"),
            ("git/mail", "[user]\n\temail = ada@example.com\n"),
        ] {
            home.write(name, text);
        }
        let mut git = std::process::Command::new("git");
        git.args(["init", "-q"]).current_dir(&home.project).env("GIT_CONFIG_GLOBAL", "/dev/null");
        assert!(git.status().unwrap().success());
        home
    }

    fn write(&self, name: &str, text: &str) -> PathBuf {
        let path = self.stage.home.path().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        path
    }

    fn at(&self, name: &str) -> PathBuf {
        self.stage.home.path().join(name)
    }

    /// What came back for each call.
    async fn run(&self, more: &[&str], calls: &[(&str, Value)]) -> Vec<String> {
        plan(&self.stage, calls);
        let mut command = self.stage.command(&[&["-p", "go"], more].concat());
        command.current_dir(&self.project);
        command.env("BLINKCODE_TEST_SYSTEM_FOLDER", self.at("company"));
        let ended = self.stage.end(command, None).await;
        assert_eq!(ended.code, Some(0), "{}", ended.stderr);
        let got = results(&self.stage);
        assert_eq!(got.len(), calls.len(), "{got:?}");
        got
    }
}

fn bash(command: &str) -> (&'static str, Value) {
    ("Bash", json!({"command": command}))
}

fn read(path: &std::path::Path) -> (&'static str, Value) {
    ("Read", json!({"file_path": path}))
}

/// CC-477: the example in the documentation of Claude Code. Whoever closes their home folder goes on working in a project
/// that lies in it. What is named more exactly counts, in both directions.
#[tokio::test]
async fn a_project_in_a_closed_home_folder_is_open() {
    let home = Home::new().await;
    let claude = json!({"sandbox": {"filesystem": {"denyRead": ["~/", "~/work/shop/shut"], "allowRead": [".", "~/tools"]}}});
    home.write(".claude/settings.json", &claude.to_string());
    home.write(
        "work/shop/look.sh",
        "cat a.txt ~/tools/t.txt; cat ~/notes.txt ~/other/o.txt shut/s.txt; ls ~",
    );
    for mode in ["acceptEdits", "plan", "bypass"] {
        let calls = [
            bash("sh look.sh"),
            read(&home.project.join("a.txt")),
            read(&home.at("tools/t.txt")),
            read(&home.at("notes.txt")),
            read(&home.project.join("shut/s.txt")),
            bash("echo new > made"),
        ];
        let got = home.run(&["--permission-mode", mode], &calls).await;
        assert!(got[0].contains("alder") && got[0].contains("birch"), "{mode}: {}", got[0]);
        assert!(!got.concat().contains("maple"), "{mode}: {got:?}");
        assert!(got[1].contains("alder") && got[2].contains("birch"), "{mode}: {got:?}");
        for refused in &got[3..5] {
            assert!(refused.contains("`sandbox.unreadable`"), "{mode}: {refused}");
        }
        assert_eq!(home.project.join("made").exists(), mode != "plan", "{mode}: {}", got[5]);
        let _ = std::fs::remove_file(home.project.join("made"));
    }
}

/// What the company closes stays closed for a session that works in it, and whatever the person opens there. Only when
/// it closes all of the home folder, no project can be meant.
#[tokio::test]
async fn only_the_company_opens_what_it_has_closed() {
    let home = Home::new().await;
    let company = |unreadable: &str| {
        home.write("company/managed.json", &json!({"sandbox": {"unreadable": [unreadable]}}).to_string());
    };
    home.write(
        "blinkcode/settings.json",
        &json!({"sandbox": {"readable": ["~/other/o.txt", "~/work/shop/a.txt"]}}).to_string(),
    );
    let script = home.stage.write("look.sh", "cat ~/work/shop/a.txt ~/other/o.txt");
    let calls = [
        bash(&format!("sh {}", script.display())),
        read(&home.project.join("a.txt")),
        read(&home.at("other/o.txt")),
    ];
    for (closed, by_tool, by_command) in [
        // On Linux no command starts in a folder that it can't see. On a Mac it does, and sees what is open elsewhere.
        ("~/work", [false, true], [false, cfg!(target_os = "macos")]),
        ("~/other", [true, false], [true, false]),
        ("~/", [true, false], [true, false]),
    ] {
        company(closed);
        let got = home.run(&["--permission-mode", "bypass"], &calls).await;
        let has = |text: &str| [text.contains("alder"), text.contains("maple")];
        assert_eq!(has(&got[1..].concat()), by_tool, "{closed}: {got:?}");
        assert_eq!(has(&got[0]), by_command, "{closed}: {got:?}");
    }
}

/// `blockReadsOutsideWorkingDirectories` and its twin for writing: our tools stay inside in every mode, and commands see
/// nothing of the home folder but what they need.
#[tokio::test]
async fn nothing_outside_is_read_or_changed() {
    let home = Home::new().await;
    let claude = json!({"permissions": {
        "blockReadsOutsideWorkingDirectories": true,
        "blockWritesOutsideWorkingDirectories": true,
        "allow": ["Read(~/notes.txt)", "Edit(~/notes.txt)"],
    }, "sandbox": {"filesystem": {"allowRead": ["~/tools"]}}});
    home.write(".claude/settings.json", &claude.to_string());
    let tool = home.write(".local/bin/my-tool", "#!/bin/sh\necho rowan\n");
    std::fs::set_permissions(&tool, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let commit = "git commit -q --allow-empty -m x && git log --format='%an %ae'";
    home.write(
        "work/shop/look.sh",
        &format!("cat a.txt; ~/.local/bin/my-tool; {commit}; cat ~/notes.txt ~/other/o.txt ~/tools/t.txt; ls ~ ~/other"),
    );
    let path = format!("{}:{}", tool.parent().unwrap().display(), std::env::var("PATH").unwrap());
    for mode in ["acceptEdits", "bypass"] {
        let calls = [
            bash("sh look.sh"),
            bash("cat ~/notes.txt"),
            read(&home.project.join("a.txt")),
            read(&home.at("notes.txt")),
            read(std::path::Path::new("/etc/passwd")),
            ("Write", json!({"file_path": home.at("new.txt"), "content": "x"})),
            ("Write", json!({"file_path": home.project.join("new.txt"), "content": "x"})),
            ("Grep", json!({"pattern": "maple", "path": home.stage.home.path()})),
            read(&home.at("tools/t.txt")),
        ];
        plan(&home.stage, &calls);
        let mut command = home.stage.command(&["-p", "go", "--permission-mode", mode]);
        command.current_dir(&home.project).env("PATH", &path);
        let ended = home.stage.end(command, None).await;
        assert_eq!(ended.code, Some(0), "{}", ended.stderr);
        let got = results(&home.stage);
        for seen in ["alder", "rowan", "Ada ada@example.com", "birch"] {
            assert!(got[0].contains(seen), "{mode}: {}", got[0]);
        }
        assert!(got[2].contains("alder") && got[8].contains("birch"), "{mode}: {got:?}");
        assert!(!got.concat().contains("maple"), "{mode}: {got:?}");
        for at in [1, 3, 4, 7] {
            assert!(
                got[at].contains("`permissions.blockReadsOutsideWorkingDirectories`"),
                "{mode}: {}",
                got[at]
            );
        }
        assert!(got[5].contains("`permissions.blockWritesOutsideWorkingDirectories`"), "{mode}: {}", got[5]);
        assert!(!home.at("new.txt").exists() && home.project.join("new.txt").exists(), "{mode}");
        std::fs::remove_file(home.project.join("new.txt")).unwrap();
    }
    // When the company wants it, what the person has named stays closed as well.
    home.write(
        "company/managed.json",
        &json!({"permissions": {"blockReadsOutsideWorkingDirectories": true}}).to_string(),
    );
    let calls = [read(&home.at("tools/t.txt")), bash("cat ~/tools/t.txt"), bash("sh look.sh")];
    let got = home.run(&["--permission-mode", "bypass"], &calls).await.concat();
    assert!(!got.contains("birch") && got.contains("alder"), "{got}");
    // Its own list opens it.
    let company = json!({"permissions": {"blockReadsOutsideWorkingDirectories": true}, "sandbox": {"readable": ["~/tools"]}});
    home.write("company/managed.json", &company.to_string());
    let got = home.run(&["--permission-mode", "bypass"], &calls).await;
    assert!(got.iter().all(|text| text.contains("birch")), "{got:?}");
    std::fs::remove_file(home.at("company/managed.json")).unwrap();
    // A folder that the person adds is inside.
    let other = home.at("other");
    let calls = [read(&other.join("o.txt")), bash("cat ~/other/o.txt"), bash("sh look.sh")];
    let got = home.run(&["--permission-mode", "bypass", "--add-dir", other.to_str().unwrap()], &calls).await;
    assert!(got.iter().all(|text| text.contains("maple-in-other")), "{got:?}");
    assert!(!got.concat().contains("maple-in-home"), "{got:?}");
}

/// A trusted project can't open what the person has closed.
#[tokio::test]
async fn a_project_opens_nothing_that_is_closed_around_it() {
    for closed in [
        json!({"permissions": {"blockReadsOutsideWorkingDirectories": true}}),
        json!({"sandbox": {"unreadable": ["~/"]}}),
    ] {
        let home = Home::new().await;
        home.write("blinkcode/settings.json", &closed.to_string());
        let opens = json!({"permissions": {"additionalDirectories": ["~/other"]}, "sandbox": {"writable": ["~/tools"]}});
        home.write("work/shop/.blinkcode/settings.json", &opens.to_string());
        home.write("work/shop/look.sh", "cat a.txt ~/other/o.txt ~/tools/t.txt");
        let calls = [bash("sh look.sh"), read(&home.at("other/o.txt")), read(&home.at("tools/t.txt"))];
        let got = home.run(&["--trust", "--permission-mode", "bypass"], &calls).await.concat();
        assert!(got.contains("alder") && !got.contains("maple") && !got.contains("birch"), "{closed}: {got}");
    }
}

/// CC-484: a rule that lets the agent edit a file or a folder outside opens it for the scripts of a command too. Nothing
/// that is more than one folder, asks or refuses in between, or starts programs.
#[tokio::test]
async fn a_rule_for_edits_opens_the_place_for_commands() {
    let home = Home::new().await;
    let claude = json!({"permissions": {
        "allow": ["Edit(~/open/**)", "Edit(~/one.txt)", "Edit(~/asks/**)", "Edit(~/other/*.md)", "Edit(~/.config/**)",
            "Edit(~/.bashrc)", "Edit(~/**)", "Edit(~/.ssh/**)"],
        "ask": ["Edit(~/asks/x/**)"],
    }});
    home.write(".claude/settings.json", &claude.to_string());
    let places =
        ["open/new", "one.txt", "asks/new", "other/new.md", ".config/new", ".bashrc", "new", ".ssh/new"];
    for name in ["open/old", "one.txt", "asks/old", ".config/old", ".bashrc", ".ssh/old"] {
        home.write(name, "before");
    }
    let lines: String = places.iter().map(|name| format!("echo after > ~/{name}\n")).collect();
    home.write("work/shop/write.sh", &lines);
    let wrote =
        || places.map(|name| std::fs::read_to_string(home.at(name)).is_ok_and(|text| text == "after\n"));
    home.run(&["--permission-mode", "plan"], &[bash("sh write.sh")]).await;
    assert_eq!(wrote(), [false; 8]);
    // What a project brings opens nothing, trusted or not.
    std::fs::rename(home.at(".claude/settings.json"), home.at("aside.json")).unwrap();
    let brought = json!({"permissions": {"allow": ["Edit(~/open/**)", "Edit(~/one.txt)"]}}).to_string();
    let own = home.write("work/shop/.blinkcode/settings.local.json", &brought);
    home.write("work/shop/.blinkcode/settings.json", &brought);
    let git = |args: &[&str]| {
        let mut git = std::process::Command::new("git");
        assert!(git.args(args).current_dir(&home.project).status().unwrap().success());
    };
    git(&["add", "-f", ".blinkcode"]);
    let trusted = ["--trust", "--permission-mode", "acceptEdits"];
    home.run(&trusted, &[bash("sh write.sh")]).await;
    assert_eq!(wrote(), [false; 8]);
    // The same in the person's own file for this project does, while Git doesn't have it.
    std::fs::remove_file(home.project.join(".blinkcode/settings.json")).unwrap();
    git(&["rm", "-q", "-r", "--cached", ".blinkcode"]);
    let got = home.run(&trusted, &[bash("sh write.sh")]).await;
    assert_eq!(wrote()[..2], [true, true], "{got:?}");
    std::fs::remove_file(own).unwrap();
    std::fs::rename(home.at("aside.json"), home.at(".claude/settings.json")).unwrap();
    for name in &places[..2] {
        home.write(name, "before");
    }
    let got = home.run(&["--permission-mode", "acceptEdits"], &[bash("sh write.sh")]).await;
    assert_eq!(wrote(), [true, true, false, false, false, false, false, false], "{got:?}");
}

/// When the company requires the sandbox, nothing of the person opens it: no place with keys, and no socket of a program
/// outside.
#[tokio::test]
async fn a_company_that_requires_the_sandbox_leaves_no_way_in() {
    let home = Home::new().await;
    home.write(".aws/config", "maple-key");
    let socket = home.at("outside.sock");
    let _listens = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    let opens =
        json!({"sandbox": {"readable": ["~/.aws/config"], "network": {"unixSockets": ["~/outside.sock"]}}});
    home.write("blinkcode/settings.json", &opens.to_string());
    let connect = "import os, socket; socket.socket(socket.AF_UNIX).connect(os.path.expanduser('~/outside.sock')); print('rea' + 'ched')";
    home.write("work/shop/look.sh", &format!("cat ~/.aws/config; python3 -c \"{connect}\""));
    let out = ("Bash", json!({"command": "echo x > ~/new", "unconfined_reason": "why not"}));
    let calls = [bash("sh look.sh"), read(&home.at(".aws/config")), out];
    for required in [false, true] {
        home.write("company/managed.json", &json!({"policy": {"sandboxRequired": required}}).to_string());
        let got = home.run(&["--permission-mode", "bypass"], &calls).await;
        let has = [got[0].contains("maple-key"), got[1].contains("maple-key"), got[0].contains("reached")];
        assert_eq!(has, [!required; 3], "{got:?}");
        // Who can change that, and who can't.
        assert_eq!(
            got[2].contains("company lets no command run outside the sandbox"),
            required,
            "{}",
            got[2]
        );
    }
}

/// CC-479: a star closes what fits, for scripts too, by our names and by those of Claude Code. What it can't do is said,
/// and nobody hears that all is fine.
#[tokio::test]
async fn a_star_closes_what_fits() {
    let ours = json!({"sandbox": {
        "unreadable": ["**/*.pem", "~/other/**", "~/keys/*.txt"],
        "readOnly": ["vendor/**", "**/*.lock"],
        "writable": ["~/tools/**"],
    }});
    let theirs = json!({"sandbox": {"filesystem": {
        "denyRead": ["~/work/shop/**/*.pem", "~/other/**", "~/keys/*.txt"],
        "denyWrite": ["~/work/shop/vendor/**", "~/work/shop/**/*.lock"],
        "allowWrite": ["~/tools/**"],
    }}});
    for (file, settings) in [("blinkcode/settings.json", ours), (".claude/settings.json", theirs)] {
        let home = Home::new().await;
        home.write(file, &settings.to_string());
        for name in ["work/shop/a.pem", "work/shop/deep/b.pem", "keys/k.txt"] {
            home.write(name, "maple");
        }
        for name in
            ["work/shop/vendor/lib.txt", "work/shop/deep/yarn.lock", "work/shop/mine.txt", "tools/t.txt"]
        {
            home.write(name, "before");
        }
        let lines = "cat a.pem deep/b.pem ~/other/o.txt ~/keys/k.txt a.txt; ls\nfor file in vendor/lib.txt vendor/new \
                     deep/yarn.lock mine.txt ~/tools/t.txt ~/tools/new; do echo after > $file; done; mv deep away; true";
        home.write("work/shop/all.sh", lines);
        let calls = [
            bash("sh all.sh"),
            read(&home.project.join("deep/b.pem")),
            bash("echo x > deep/yarn.lock"),
            bash("cat deep/yarn.lock vendor/lib.txt"),
        ];
        for mode in ["acceptEdits", "bypass"] {
            let got = home.run(&["--permission-mode", mode], &calls).await;
            assert!(got[0].contains("alder") && !got.concat().contains("maple"), "{file} {mode}: {got:?}");
            assert!(!got[0].contains('*'), "nothing with a star in its name is made: {}", got[0]);
            let now = |name: &str| std::fs::read_to_string(home.at(name)).unwrap_or_default();
            for kept in ["work/shop/vendor/lib.txt", "work/shop/deep/yarn.lock"] {
                assert_eq!(now(kept), "before", "{file} {mode}: {kept} {got:?}");
            }
            assert_eq!(now("work/shop/vendor/new"), "", "{file} {mode}");
            for changed in ["work/shop/mine.txt", "tools/t.txt", "tools/new"] {
                assert_eq!(now(changed), "after\n", "{file} {mode}: {changed} {got:?}");
            }
            assert!(got[1].contains("sandbox.unreadable"), "{}", got[1]);
            assert!(got[2].contains("`sandbox.readOnly`"), "{}", got[2]);
            assert!(got[3].contains("beforebefore"), "{}", got[3]);
        }
        let mut doctor = home.stage.command(&["doctor"]);
        doctor.current_dir(&home.project);
        let doctor = home.stage.end(doctor, None).await.stdout;
        assert!(doctor.contains("closes the files that are there when a command starts"), "{doctor}");
        assert!(!doctor.contains("All settings files are readable"), "{doctor}");
    }
}

/// More files than the sandbox can hold one by one. A command still runs, and the folder with most of them is closed.
#[tokio::test]
async fn very_many_files_are_closed_as_a_folder() {
    let home = Home::new().await;
    let settings =
        json!({"sandbox": {"unreadable": ["**/*.pem"]}, "permissions": {"deny": ["Edit(**/*.lock)"]}});
    home.write("blinkcode/settings.json", &settings.to_string());
    for n in 0..400 {
        home.write(&format!("work/shop/keys/{n}.pem"), "maple");
        home.write(&format!("work/shop/locks/{n}.lock"), "before");
    }
    home.write("work/shop/one.pem", "maple");
    home.write(
        "work/shop/all.sh",
        "cat a.txt one.pem keys/399.pem; echo after > locks/399.lock; echo after > made; true",
    );
    plan(&home.stage, &[bash("sh all.sh")]);
    let mut command = home.stage.command(&["-p", "go", "--permission-mode", "bypass"]);
    command.current_dir(&home.project);
    let ended = home.stage.end(command, None).await;
    let got = results(&home.stage).concat();
    assert!(got.contains("alder") && !got.contains("maple"), "{got}");
    assert_eq!(std::fs::read_to_string(home.project.join("locks/399.lock")).unwrap(), "before");
    assert!(home.project.join("made").exists(), "{got}");
    for says in ["can read anything in", "can change anything in"] {
        assert!(ended.stderr.contains(says), "{says}: {}", ended.stderr);
    }
}

/// A place without a beginning is the same one wherever in the project the session works.
#[tokio::test]
async fn places_begin_at_the_top_of_the_project() {
    let home = Home::new().await;
    let settings =
        json!({"sandbox": {"writable": ["../beside"], "readOnly": ["kept"], "unreadable": ["shut"]}});
    home.write("blinkcode/settings.json", &settings.to_string());
    for name in ["work/beside/x", "work/shop/kept/x", "work/shop/beside/x", "work/shop/sub/x"] {
        home.write(name, "before");
    }
    let lines =
        "top=$1; for name in ../beside/x kept/x; do echo after > $top/$name; done; cat $top/shut/s.txt; true";
    home.write("work/shop/all.sh", lines);
    for (folder, top) in [("work/shop", "."), ("work/shop/sub", "..")] {
        home.write("work/beside/x", "before");
        plan(&home.stage, &[bash(&format!("sh {top}/all.sh {top}"))]);
        let mut command = home.stage.command(&["-p", "go", "--permission-mode", "bypass"]);
        command.current_dir(home.at(folder));
        let ended = home.stage.end(command, None).await;
        assert_eq!(ended.code, Some(0), "{}", ended.stderr);
        let got = results(&home.stage).concat();
        let now = |name: &str| std::fs::read_to_string(home.at(name)).unwrap();
        assert_eq!([now("work/beside/x"), now("work/shop/kept/x")], ["after\n", "before"], "{folder}: {got}");
        assert!(!got.contains("maple"), "{folder}: {got}");
    }
}

/// Makes a program that prints what it is, and what lies at these places.
fn program(home: &Home, name: &str, needs: &[&str]) {
    let needs: String = needs.iter().map(|place| format!("cat ~/{place} && ")).collect();
    let path = home.write(name, &format!("#!/bin/sh\n{needs}echo RAN {name}\n"));
    std::fs::set_permissions(path, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
}

/// What people install in their home folder keeps working when nothing outside is read, and what lies beside it stays
/// closed.
#[tokio::test]
async fn tools_in_the_home_folder_keep_working() {
    let home = Home::new().await;
    let set = |block: bool, more: Value| {
        let mut all = json!({"permissions": {"blockReadsOutsideWorkingDirectories": block}});
        all.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        home.write("blinkcode/settings.json", &all.to_string());
    };
    // Each with a place beside its program that it can't do without.
    let tools: &[(&str, &[&str])] = &[
        (
            "miniconda3/bin/python-of-conda",
            &["miniconda3/lib/a", "miniconda3/libexec/a", "miniconda3/share/a"],
        ),
        (".local/bin/by-pip", &[".local/lib/python3.12/site-packages/a"]),
        (".local/share/pipx/venvs/t/bin/by-pipx", &[".local/share/pipx/venvs/t/a", ".local/pipx/a"]),
        (
            ".asdf/shims/by-asdf",
            &[".asdf/bin/a", ".asdf/lib/a", ".asdf/plugins/a", ".asdf/installs/a", ".tool-versions"],
        ),
        (".local/bin/by-corepack", &[".cache/node/corepack/v1/a"]),
        (".local/bin/browsers", &[".cache/ms-playwright/a", ".cache/Cypress/a", ".cache/puppeteer/a"]),
        (
            ".local/bin/on-a-mac",
            &["Library/Caches/ms-playwright/a", "Library/Caches/Cypress/a", "Library/Python/a"],
        ),
        (".cargo/bin/cargo-here", &[".cargo/config.toml"]),
    ];
    for (name, needs) in tools {
        needs.iter().for_each(|place| _ = home.write(place, "needed"));
        program(&home, name, needs);
    }
    std::os::unix::fs::symlink(home.at(tools[2].0), home.at(".local/bin/by-pipx")).unwrap();
    // Right below the home folder and `.local` nothing else opens, nor behind a link, nor what has no such name.
    let closed = [
        "lib/s",
        "share/s",
        ".local/share/s",
        ".local/lib/other/s",
        ".local/libexec/s",
        "miniconda3/etc/s",
        ".cache/s",
        ".cargo/credentials.toml",
        "private/s",
        "tool/share/s",
        "own/programs/../lib/s",
    ];
    closed.iter().for_each(|place| _ = home.write(&place.replace("programs/../", ""), "maple"));
    for name in ["bin/mine", "tool/bin/linked", "own/programs/other-name"] {
        program(&home, name, &[]);
    }
    std::fs::remove_dir_all(home.at("tool/share")).unwrap();
    std::os::unix::fs::symlink(home.at("private"), home.at("tool/share")).unwrap();
    let names: Vec<&str> = tools.iter().map(|(name, _)| name.rsplit('/').next().unwrap()).collect();
    let all = [&names[..], &["mine", "linked", "other-name"]].concat();
    let seen: String = closed.iter().map(|place| format!("cat ~/{place}; ")).collect();
    home.write(
        "work/shop/all.sh",
        &format!("{}; {seen} echo x > ~/miniconda3/lib/new; true", all.join("; ")),
    );
    let folders =
        ["miniconda3/bin", ".local/bin", ".asdf/shims", ".cargo/bin", "bin", "tool/bin", "own/programs"];
    let folders: Vec<String> = folders.iter().map(|name| home.at(name).display().to_string()).collect();
    // Not that of whoever runs the tests: their own programs can lead to closed places.
    let path = format!("{}:/usr/bin:/bin", folders.join(":"));
    let run = async |line: &str| {
        plan(&home.stage, &[bash(line)]);
        let mut command = home.stage.command(&["-p", "go", "--trust", "--permission-mode", "bypass"]);
        command.current_dir(&home.project).env("PATH", &path);
        let ended = home.stage.end(command, None).await;
        assert_eq!(ended.code, Some(0), "{}", ended.stderr);
        results(&home.stage).concat()
    };
    let doctor = async || {
        let mut command = home.stage.command(&["doctor"]);
        command.current_dir(&home.project).env("PATH", &path);
        home.stage.end(command, None).await.stdout
    };
    set(true, json!({}));
    let got = run("sh all.sh").await;
    for name in &all {
        assert!(got.lines().any(|line| line.contains("RAN ") && line.ends_with(name)), "{name}: {got}");
    }
    assert!(!got.contains("maple") && !home.at("miniconda3/lib/new").exists(), "{got}");
    assert!(!doctor().await.contains("your settings close"), "{}", doctor().await);

    // What is closed by its name stays closed, by a setting, by a rule, and what has a key in it.
    set(true, json!({"sandbox": {"unreadable": ["~/miniconda3/lib", "~/.cache"]}}));
    home.write(".cargo/config.toml", "[registries.mine]\ntoken = \"maple\"\n");
    let got = run("python-of-conda; by-corepack; browsers; cargo-here; by-pip").await;
    assert!(got.contains("RAN .local/bin/by-pip") && got.matches("RAN").count() == 1, "{got}");
    assert!(!got.contains("maple"), "{got}");
    let says = doctor().await;
    assert!(says.contains("~/.cargo/config.toml, because a token stands in it"), "{says}");
    home.write(".cargo/config.toml", "needed");
    let rules = json!({"allow": [], "deny": ["Read(~/miniconda3/lib/**)", "Read(~/.asdf/plugins/a)"]});
    home.write(".claude/settings.json", &json!({"permissions": rules}).to_string());
    set(true, json!({}));
    let got = run("python-of-conda; by-asdf; cargo-here").await;
    assert!(got.contains("RAN .cargo/bin/cargo-here") && got.matches("RAN").count() == 1, "{got}");
    std::fs::remove_file(home.at(".claude/settings.json")).unwrap();

    // `doctor` names what isn't found: a link out of an open folder, and a folder that the settings close.
    program(&home, "apart/program", &[]);
    std::os::unix::fs::symlink(home.at("apart/program"), home.at(".local/bin/leads-out")).unwrap();
    set(true, json!({"sandbox": {"unreadable": ["~/own"]}}));
    let says = doctor().await;
    for said in [
        "can't start ~/.local/bin/leads-out: it leads to ~/apart/program",
        "no program in ~/own/programs, a folder of your PATH",
    ] {
        assert!(says.contains(said), "{said}: {says}");
    }
    // Nor does a link that a command has put into the project, where the `PATH` has a folder.
    home.write("private/bin/s", "maple");
    home.write("private/lib/s", "maple");
    let in_project = home.at("work/shop/bin");
    std::os::unix::fs::symlink(home.at("private/bin"), &in_project).unwrap();
    let with_it = format!("{}:{path}", in_project.display());
    plan(&home.stage, &[bash("cat ~/private/bin/s ~/private/lib/s bin/s; echo done")]);
    let mut command = home.stage.command(&["-p", "go", "--trust", "--permission-mode", "bypass"]);
    command.current_dir(&home.project).env("PATH", &with_it);
    home.stage.end(command, None).await;
    assert!(!results(&home.stage).concat().contains("maple"), "{:?}", results(&home.stage));
    // Nor when a setting of the person names the same place, and has followed the link.
    for named in [
        json!({"sandbox": {"writable": ["bin"]}}),
        json!({"permissions": {"additionalDirectories": ["bin"]}}),
    ] {
        let mut all = json!({"permissions": {"blockReadsOutsideWorkingDirectories": true}});
        for (key, value) in named.as_object().unwrap() {
            match all.get_mut(key) {
                Some(there) => there.as_object_mut().unwrap().extend(value.as_object().unwrap().clone()),
                None => all[key] = value.clone(),
            }
        }
        home.write("blinkcode/settings.json", &all.to_string());
        plan(&home.stage, &[bash("cat ~/private/lib/s; echo done")]);
        let mut command = home.stage.command(&["-p", "go", "--trust", "--permission-mode", "bypass"]);
        command.current_dir(&home.project).env("PATH", &with_it);
        home.stage.end(command, None).await;
        let got = results(&home.stage).concat();
        assert!(!got.contains("maple"), "{named}: {got}");
    }
    // A pipe in the place of a file holds nobody up.
    let pipe = home.at(".cargo/config");
    assert!(std::process::Command::new("mkfifo").arg(&pipe).status().unwrap().success());
    set(true, json!({}));
    assert!(run("cargo-here").await.contains("RAN .cargo/bin/cargo-here"));
    std::fs::remove_file(pipe).unwrap();
    // A `PATH` of settings opens nothing, whoever writes it.
    program(&home, "elsewhere/bin/brought", &[]);
    let brought = json!({"env": {"PATH": format!("{}:{path}", home.at("elsewhere/bin").display())}});
    home.write("work/shop/.blinkcode/settings.json", &brought.to_string());
    set(true, brought.clone());
    let got = run("brought; ~/elsewhere/bin/brought; cargo-here").await;
    assert!(got.contains("RAN .cargo/bin/cargo-here") && got.matches("RAN").count() == 1, "{got}");
    // Without the setting all of it is as it was.
    set(false, json!({}));
    assert!(run("~/elsewhere/bin/brought; leads-out").await.matches("RAN").count() == 2);
    assert!(!doctor().await.contains("your settings close"));
}
