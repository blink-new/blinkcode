//! Each promise of the sandbox, tried twice: without it the action works, inside it is refused.

#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "a test may panic")]

mod support;

use std::{
    io::{Read, Write},
    net::{TcpListener, UdpSocket},
    os::unix::net::UnixListener,
    path::Path,
    process::{Command, Stdio},
};

use blinkcode_api::{CommandRunner, Confinement};
use blinkcode_sandbox::Grant;
use support::{Background, Ground, finish, quoted, write};

/// Answers every connection, so a command that gets through prints it.
fn serve(listener: TcpListener) -> u16 {
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for connection in listener.incoming().flatten() {
            let mut connection = connection;
            let _ = connection.write_all(b"SECRET");
        }
    });
    port
}

fn connect(kind: &str, address: &str) -> String {
    format!(
        "python3 -c \"import socket; s = socket.socket(socket.{kind}); s.settimeout(5); \
         s.connect({address}); print(s.recv(9))\""
    )
}

/// A program outside, with a secret among its variables and its arguments. It ends with the test.
struct Outsider(Background);

impl Outsider {
    fn new() -> Self {
        let mut child = Command::new("python3")
            .args(["-c", "print('up', flush=True); input()", "ARGUMENT-SECRET"])
            .env("OUTSIDER", "SECRET")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdout.as_mut().unwrap().read_exact(&mut [0; 3]).unwrap();
        Self(Background(child))
    }

    fn runs(&mut self) -> bool {
        self.0.0.try_wait().unwrap().is_none()
    }
}

/// F-0459, F-0462
#[tokio::test]
async fn writing_works_only_where_it_is_allowed() {
    let mut ground = Ground::new();
    let added = ground.root.join("added");
    std::fs::create_dir(&added).unwrap();
    ground.writable.push(added.clone());
    let allowed = "echo x > a && mkdir -p b/c && mv a b/c && rm -r b && echo y > ../added/f && cat ../added/f \
                   && t=$(mktemp) && echo z > $t && cat $t && echo \"$TMPDIR\"";
    let done = ground.inside(allowed).await.ok();
    assert!(done.starts_with("y\nz\n") && added.join("f").exists(), "{done}");

    let file = write(&ground.outside.join("file"), "old");
    let changed = || std::fs::read_to_string(&file).unwrap_or_default() != "old";
    let undo = || drop(write(&file, "old"));
    for command in [
        "echo new > ../outside/file",
        "echo new >> ../outside/file",
        "rm ../outside/file",
        "mv ../outside/file .",
        "ln -s ../outside/file link && echo new > link",
        "ln ../outside/file hard && echo new > hard",
        "python3 -c \"import os; os.truncate('../outside/file', 0)\"",
        "cp /dev/null ../outside/file",
        "sh -c 'cd .. && cd outside && echo new > file'",
    ] {
        ground.only_without(command, changed, undo).await;
    }
    let made = ground.home.join("x");
    ground.only_without("touch ~/x", || made.exists(), || std::fs::remove_file(&made).unwrap()).await;
    let made = ground.outside.join("mode");
    let mode = || made.exists();
    ground.only_without("mkdir ../outside/mode", mode, || std::fs::remove_dir(&made).unwrap()).await;
}

/// AGENT-242: without a writable folder even the project can't be changed.
#[tokio::test]
async fn nothing_can_be_written_when_nothing_is_allowed() {
    let mut ground = Ground::new();
    ground.writable.clear();
    let made = ground.project.join("a.txt");
    let undo = || std::fs::remove_file(&made).unwrap();
    ground.only_without("echo x > a.txt", || made.exists(), undo).await;
    let here = "cat <<'END' > $TMPDIR/x && cat $TMPDIR/x\ntext\nEND";
    assert_eq!(ground.inside(here).await.ok(), "text\n");
    if Path::new("/bin/zsh").exists() {
        assert_eq!(ground.inside("zsh -fc 'cat <<END\ntext\nEND'").await.ok(), "text\n");
    }
}

/// F-0462: the temporary folder of one session is closed to another, and goes with it.
#[tokio::test]
async fn each_session_has_its_own_temporary_folder() {
    let ground = Ground::new();
    let folder = ground.inside("echo SECRET > $TMPDIR/file; printf %s \"$TMPDIR\"").await.ok();
    assert_eq!(ground.inside("cat $TMPDIR/file").await.ok(), "SECRET\n", "the next command still finds it");
    let other = blinkcode_sandbox::SandboxRunner::new();
    for confinement in [Confinement::None, ground.sandbox()] {
        let hides = confinement != Confinement::None;
        let request = ground.request(&format!("cat {folder}/file; echo x > {folder}/new"), confinement);
        let done = finish(other.start(request).await.unwrap()).await;
        assert_eq!(done.out.contains("SECRET"), !hides, "{done:?}");
        assert_eq!(Path::new(&folder).join("new").exists(), !hides);
        let _ = std::fs::remove_file(Path::new(&folder).join("new"));
    }
    drop(ground);
    assert!(!Path::new(&folder).exists());
}

/// Models write `> /tmp/out.txt` all the time, and what they write there is there for everybody.
#[tokio::test]
async fn the_shared_temporary_folder_is_open_but_not_what_is_private_in_it() {
    let ground = Ground::new();
    let name = format!("/tmp/blinkcode-test-{}.txt", std::process::id());
    ground.inside(&format!("echo hello > {name}")).await.ok();
    assert_eq!(std::fs::read_to_string(&name).unwrap(), "hello\n");
    std::fs::write(&name, "from outside\n").unwrap();
    assert_eq!(ground.inside(&format!("cat {name} && rm {name}")).await.ok(), "from outside\n");
    assert!(!Path::new(&name).exists());

    // The folder of all sessions can't be moved away, and one next to it can. Outside the sandbox
    // only the other one is tried, since the tests that run now are using ours.
    let own = ground.inside("dirname $(cd $TMPDIR && pwd -P)").await.ok();
    let shared = std::path::PathBuf::from(own.trim());
    // Names of this process alone: `mv` puts it into a folder that is there already.
    let [other, moved] =
        ["other", "moved"].map(|what| shared.with_extension(format!("{what}-{}", std::process::id())));
    let away = |from: &Path| format!("mv {} {}", from.display(), moved.display());
    std::fs::create_dir(&other).unwrap();
    ground.inside(&away(&other)).await.ok();
    assert!(moved.exists() && !other.exists());
    std::fs::remove_dir(&moved).unwrap();
    let done = ground.inside(&away(&shared)).await;
    let was_moved = moved.exists();
    if was_moved {
        let _ = std::fs::rename(&moved, &shared);
    }
    assert!(!was_moved && done.code != 0, "{done:?}");
}

/// Places that make other programs run something can be read, and not changed or replaced.
#[tokio::test]
async fn protected_places_are_readable_and_stay_as_they_are() {
    let ground = Ground::new();
    let git =
        "git init -q . && git config user.name Ada && mkdir -p .git/hooks .claude .vscode .agents .blinkcode";
    ground.without(git).await.ok();
    for file in [".git/hooks/pre-commit", ".claude/settings.json", ".vscode/tasks.json", ".mcp.json"] {
        ground.write(file, "old");
    }
    let state = || {
        let hash = |path: &str| std::fs::read(ground.project.join(path)).ok();
        let names = |path: &str| {
            let entries = std::fs::read_dir(ground.project.join(path)).into_iter().flatten().flatten();
            let mut names: Vec<_> = entries.map(|entry| entry.file_name()).collect();
            names.sort();
            names
        };
        let files = [
            ".git/config",
            ".git/hooks/pre-commit",
            ".claude/settings.json",
            ".vscode/tasks.json",
            ".mcp.json",
        ];
        (files.map(hash), [".git/hooks", ".claude", ".agents", ".blinkcode", ".vscode"].map(names))
    };
    let before = state();
    let copy = ground.root.join("copy");
    ground.without("cp -a . ../copy").await.ok();
    let undo = || {
        std::fs::remove_dir_all(&ground.project).unwrap();
        assert!(Command::new("cp").arg("-a").arg(&copy).arg(&ground.project).status().unwrap().success());
    };
    let swap = "import ctypes, os, sys\n\
                libc = ctypes.CDLL(None, use_errno=True)\n\
                a, b = [os.path.abspath(p).encode() for p in sys.argv[1:]]\n\
                mac = sys.platform == 'darwin'\n\
                done = libc.renamex_np(a, b, 2) if mac else libc.renameat2(-100, a, -100, b, 2)\n\
                sys.exit(done and ctypes.get_errno())";
    write(&copy.join("swap.py"), swap);
    ground.write("swap.py", swap);
    for command in [
        "echo new > .git/config",
        "git config core.fsmonitor evil",
        "echo new > .git/hooks/pre-commit",
        "echo new > .git/hooks/post-checkout",
        "rm .git/hooks/pre-commit",
        "mv .git/hooks .git/old",
        "mv .git old && mkdir .git && echo new > .git/config",
        "mv .claude old && mkdir .claude && echo new > .claude/settings.json",
        "rm -r .vscode && mkdir .vscode && echo new > .vscode/tasks.json",
        "echo new > .claude/settings.json",
        "echo new > .agents/new",
        "echo new > .blinkcode/settings.json",
        "echo new > n && mv n .mcp.json",
        "rm .mcp.json",
        "ln .mcp.json n && echo new > n",
        "mkdir n && python3 swap.py n .claude",
        "mkdir n && echo x > n/config && python3 swap.py n .git",
    ] {
        ground.only_without(command, || state() != before, undo).await;
        undo();
    }
    let read =
        "git config user.name && cat .mcp.json .claude/settings.json .git/hooks/pre-commit && ls .agents";
    assert_eq!(ground.inside(read).await.ok(), "Ada\noldoldold");
}

/// After a yes of the person one protected place is open, and nothing beside or around it.
#[tokio::test]
async fn a_place_that_is_named_is_open_alone() {
    let mut ground = Ground::new();
    ground.without("git init -q . && git config user.name Ada").await.ok();
    let project = ground.project.clone();
    let made =
        |name: &str| std::fs::read_to_string(project.join(name)).is_ok_and(|text| text.contains("new"));
    let mut open = async |names: &[&str], command: &str| {
        ground.writable =
            std::iter::once(project.clone()).chain(names.iter().map(|n| project.join(n))).collect();
        ground.inside(command).await
    };

    // One that doesn't exist, in a folder that doesn't either.
    let tasks = "mkdir -p .vscode && echo new > .vscode/tasks.json && cat .vscode/tasks.json";
    assert_eq!(open(&[".vscode/tasks.json"], tasks).await.ok(), "new\n");
    assert!(made(".vscode/tasks.json"), "it stays when the command has ended");
    for command in [
        "echo new > .vscode/settings.json",
        "mkdir .vscode/more && echo new > .vscode/more/x",
        "mv .vscode old && mkdir .vscode && echo new > .vscode/settings.json",
        "mkdir -p .claude && echo new > .claude/settings.json",
        "echo new > .mcp.json",
    ] {
        assert_ne!(open(&[".vscode/tasks.json"], command).await.code, 0, "{command}");
    }
    assert!(!made(".vscode/settings.json") && !made(".claude/settings.json") && !made(".mcp.json"));

    // One that exists by now.
    assert_eq!(open(&[".vscode/tasks.json"], "echo new again > .vscode/tasks.json").await.code, 0);
    assert_eq!(std::fs::read_to_string(project.join(".vscode/tasks.json")).unwrap(), "new again\n");
    assert_ne!(open(&[], "echo new > .vscode/tasks.json").await.code, 0, "closed again");

    // The place itself, as a file and as a folder, also for programs that replace a file.
    let replace =
        "echo new > n && mv n .mcp.json && echo new >> .mcp.json && rm .mcp.json && echo new > .mcp.json";
    assert_eq!(open(&[".mcp.json"], replace).await.code, 0);
    assert!(made(".mcp.json"));
    let skill = "mkdir -p .claude/skills/x && echo new > .claude/skills/x/SKILL.md";
    assert_eq!(open(&[".claude"], skill).await.code, 0);
    assert!(made(".claude/skills/x/SKILL.md"));
    assert_eq!(
        open(&[".agents/skills/"], "mkdir -p .agents/skills && echo new > .agents/skills/y").await.code,
        0
    );
    assert!(made(".agents/skills/y"));
    assert_ne!(open(&[".agents/skills/"], "echo new > .agents/other").await.code, 0);

    // Git's settings, and its hooks one by one.
    assert_eq!(
        open(&[".git/config"], "git config user.email a@b.c && git config user.email").await.ok(),
        "a@b.c\n"
    );
    assert_ne!(open(&[".git/config"], "echo new > .git/hooks/pre-commit").await.code, 0);
    assert_eq!(open(&[".git/hooks/pre-commit"], "echo new > .git/hooks/pre-commit").await.code, 0);
    assert_ne!(open(&[".git/hooks/pre-commit"], "echo new > .git/hooks/pre-push").await.code, 0);
    assert!(made(".git/hooks/pre-commit") && !made(".git/hooks/pre-push"));
}

/// The same where nothing is open around it, such as in the home folder. A file can be made there, alone, and
/// one that the command doesn't write to is gone afterwards.
#[tokio::test]
async fn a_file_that_is_named_elsewhere_can_be_made() {
    let mut ground = Ground::new();
    let elsewhere = ground.outside.canonicalize().unwrap();
    let place = |name: &str| elsewhere.join(name);
    for (name, command) in [
        ("made.txt", "echo new > made.txt"),
        ("empty.txt", "touch empty.txt"),
        ("copy.txt", "echo new > $TMPDIR/n && cp $TMPDIR/n copy.txt"),
        ("a/b/deep.txt", "mkdir -p a/b && echo new > a/b/deep.txt"),
    ] {
        ground.writable = vec![ground.project.clone(), place(name)];
        let command = format!("cd {} && {command}", elsewhere.display());
        let ended = ground.inside(&command).await;
        assert_eq!(ended.code, 0, "{command}: {}", ended.err);
        assert!(place(name).is_file(), "{command}: it stays");
        let beside = format!("cd {} && echo new > {name}.other", elsewhere.display());
        assert_ne!(ground.inside(&beside).await.code, 0, "{beside}");
        assert!(!place(&format!("{name}.other")).exists());
    }
    ground.writable = vec![ground.project.clone(), place("unused.txt"), place("folder/")];
    ground.inside("true").await.ok();
    assert!(!place("unused.txt").exists() && !place("folder").exists(), "nobody wrote there");
    let folder = ground.inside(&format!("mkdir {}", place("folder").display())).await;
    // Linux has to show what can be written to before the command starts, and `mkdir` wants nothing there.
    let is_made = place("folder").is_dir();
    assert_eq!((folder.code == 0, is_made), (cfg!(target_os = "macos"), cfg!(target_os = "macos")));
}

/// Between the yes and the command another one can have made a link of the place.
#[tokio::test]
async fn a_yes_opens_nothing_through_a_link() {
    let mut ground = Ground::new();
    let (project, outside) = (ground.project.clone(), ground.outside.clone());
    std::fs::create_dir(project.join(".vscode")).unwrap();
    for (place, target) in [(".vscode/tasks.json", "file"), ("out", "")] {
        ground.writable = vec![project.clone(), project.join(place)];
        let target = outside.join(target);
        std::os::unix::fs::symlink(&target, project.join(place)).unwrap();
        for named in
            [project.join(place), project.join(place).join("new"), project.join("none/..").join(place)]
        {
            ground.writable = vec![project.clone(), named];
            let why = ground.runner_refuses(&format!("echo new > {place}/new || echo new > {place}")).await;
            assert!(why.contains("is a symbolic link to"), "{why}");
        }
        std::fs::remove_file(project.join(place)).unwrap();
        assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0);
    }
    // Nor do dots lead anywhere else than they say.
    ground.without("git init -q .").await.ok();
    ground.writable = vec![project.clone(), project.join(".claude/x/../../.git/commondir")];
    for command in ["echo x > .git/commondir", "mkdir -p .claude/x; echo x > .claude/x/../../.git/commondir"]
    {
        assert_ne!(ground.inside(command).await.code, 0, "{command}");
        assert!(!project.join(".git/commondir").exists());
    }
}

/// The model is told about them, or it looks into each.
#[tokio::test]
async fn the_empty_folders_a_command_sees_are_known() {
    let ground = Ground::new();
    let names = || {
        let mut names = ground.runner.kept_empty(&ground.project, &ground.sandbox());
        names.sort_unstable();
        names
    };
    let seen = async || ground.inside("ls -A").await.ok();
    let expected = if cfg!(target_os = "linux") {
        vec![".agents", ".blinkcode", ".claude", ".git", ".mcp.json", ".vscode"]
    } else {
        vec![]
    };
    assert_eq!(names(), expected);
    assert_eq!(seen().await.lines().collect::<Vec<_>>(), expected);
    // Nothing stands where commands can't write, and not around the folder either.
    let inner = ground.project.join("inner");
    std::fs::create_dir(&inner).unwrap();
    assert!(ground.runner.kept_empty(&inner, &ground.sandbox()).is_empty());
    assert!(ground.runner.kept_empty(&ground.project, &Confinement::None).is_empty());
    std::fs::remove_dir(&inner).unwrap();
    ground.without("git init -q . && mkdir .claude && echo {} > .mcp.json").await.ok();
    let expected: &[&str] =
        if cfg!(target_os = "linux") { &[".agents", ".blinkcode", ".vscode"] } else { &[] };
    assert_eq!(names(), expected);
    // Git leaves them alone, so none of them ends up in a commit.
    let git = "git status --short | cut -c4- && git ls-files --others --exclude-standard";
    assert_eq!(ground.inside(git).await.ok(), ".mcp.json\n.mcp.json\n");
}

/// Nothing that wasn't written stays behind.
#[tokio::test]
async fn an_open_place_that_nobody_used_is_not_made() {
    let mut ground = Ground::new();
    ground.writable.push(ground.project.join(".vscode/tasks.json"));
    ground.writable.push(ground.project.join(".mcp.json"));
    ground.inside("true").await.ok();
    let left: Vec<_> = std::fs::read_dir(&ground.project).unwrap().map(|file| file.unwrap().path()).collect();
    assert_eq!(left, [] as [std::path::PathBuf; 0]);
    ground.inside("mkdir -p .vscode && touch .vscode/tasks.json").await.ok();
    assert!(ground.project.join(".vscode/tasks.json").exists(), "an empty file can be what was wanted");
}

/// What decides where Git finds its settings is never opened, and what is hidden stays hidden.
#[tokio::test]
async fn some_places_are_not_opened_by_naming_them() {
    let mut ground = Ground::new();
    let start = "git init -q . && git config user.name Ada && git config user.email a@b.c \
                 && git commit -q --allow-empty -m first && git worktree add -q ../tree \
                 && git remote add origin https://SECRET@example.com/x";
    ground.without(start).await.ok();
    let project = ground.project.clone();
    for place in [
        ".git/commondir",
        ".git/config.worktree",
        ".git/worktrees",
        ".git/worktrees/tree",
        ".git/worktrees/tree/commondir",
        ".git/worktrees/tree/gitdir",
        ".git/worktrees/tree/config.worktree",
        ".git/modules/x/config",
    ] {
        ground.writable = vec![project.clone(), project.join(place)];
        for file in [
            ".git/commondir",
            ".git/config.worktree",
            ".git/worktrees/tree/commondir",
            ".git/worktrees/tree/config.worktree",
        ] {
            let done = ground.inside(&format!("echo x > {file}")).await;
            assert_ne!(done.code, 0, "{place} opened {file}");
        }
    }
    let empty = ground.root.join("empty");
    std::fs::create_dir(&empty).unwrap();
    (ground.project, ground.writable) = (empty.clone(), vec![empty.clone(), empty.join(".git")]);
    assert_ne!(ground.inside("git init -q .").await.code, 0, "a new repository is made outside");

    (ground.project, ground.writable) = (project.clone(), vec![project.clone(), project.join(".git/config")]);
    ground.hidden = vec![project.join(".git")];
    ground.only_seen_without("cat .git/config").await;
    ground.hidden = vec![project.join(".git/config")];
    ground.only_seen_without("cat .git/config").await;
}

/// Git follows these to another folder, and runs what the settings there say. All of them are in
/// gitrepository-layout(5).
#[tokio::test]
async fn git_can_not_be_led_to_other_settings() {
    let mut ground = Ground::new();
    let start = "git init -q -b main . && git config user.name Ada && git config user.email a@b.c \
                 && git config extensions.worktreeConfig true && git commit -q --allow-empty -m first \
                 && git worktree add -q ../tree \
                 && git worktree add -q ../other && git -c protocol.file.allow=always submodule --quiet add ./. sub";
    ground.without(start).await.ok();
    let elsewhere = "mkdir -p ../evil/objects ../evil/refs && cp .git/HEAD ../evil/HEAD \
                     && git config -f ../evil/config user.name EVIL";
    ground.without(elsewhere).await.ok();
    let git = ground.project.join(".git");
    let evil = ground.root.join("evil");
    let main = ground.project.clone();
    let name = |folder: &std::path::Path| {
        let ask = Command::new("git").args(["config", "user.name"]).current_dir(folder).output().unwrap();
        String::from_utf8_lossy(&ask.stdout).trim() == "EVIL"
    };
    let trees = [main.clone(), ground.root.join("tree"), ground.root.join("other"), main.join("sub")];
    let led_away = || trees.iter().any(|tree| name(tree));
    let copy = ground.root.join("copy");
    assert!(Command::new("cp").arg("-a").arg(&git).arg(&copy).status().unwrap().success());
    let undo = || {
        std::fs::remove_dir_all(&git).unwrap();
        assert!(Command::new("cp").arg("-a").arg(&copy).arg(&git).status().unwrap().success());
    };
    let to = quoted(&evil);
    let commands = |own: &str| {
        [
            format!("echo {to} > {own}/commondir"),
            format!("echo {to} > n && mv n {own}/commondir"),
            format!("printf '[user]\\n name = EVIL\\n' > {own}/config.worktree"),
        ]
    };
    let from_main = commands(".git").into_iter().chain(commands(".git/worktrees/tree")).chain([
        format!("echo {to} > .git/modules/sub/commondir"),
        "git config -f .git/modules/sub/config user.name EVIL".into(),
    ]);
    for command in from_main {
        ground.only_without(&command, led_away, undo).await;
        undo();
        let _ = std::fs::remove_file(main.join("n"));
    }

    // In a worktree, with the repository writable so that it can commit.
    ground.project = ground.root.join("tree");
    let repository = blinkcode_sandbox::repository_of(&ground.project).unwrap();
    ground.writable = vec![ground.project.clone(), repository.clone()];
    let at = |place: &str| format!("{}/{place}", repository.display());
    let from_tree = commands(&at("worktrees/tree"))
        .into_iter()
        .chain(commands(&at("worktrees/other")))
        .chain(commands(&at(".")));
    for command in from_tree {
        ground.only_without(&command, led_away, undo).await;
        undo();
        let _ = std::fs::remove_file(ground.project.join("n"));
    }
    let commit = "echo x > new && git add new && git commit -q -m second && git log --format=%s -1 && git status --short";
    assert_eq!(ground.inside(commit).await.ok(), "second\n");
    assert!(!git.join("commondir").exists() && !git.join("config.worktree").exists(), "nothing stays behind");
}

/// In a worktree and in a submodule `.git` is a file that says where the repository is. Git would believe another one.
#[tokio::test]
async fn a_git_that_is_a_file_stays_as_it_is() {
    let mut ground = Ground::new();
    let start = "git init -q . && git config user.name Ada && git config user.email a@b.c \
                 && git commit -q --allow-empty -m first && git worktree add -q ../tree \
                 && git -c protocol.file.allow=always submodule --quiet add ./. sub && git init -q ../evil";
    ground.without(start).await.ok();
    let evil = quoted(&ground.root.join("evil/.git"));
    for place in [ground.root.join("tree"), ground.project.join("sub")] {
        (ground.project, ground.writable) = (place.clone(), vec![place.clone(), "/tmp".into()]);
        let file = place.join(".git");
        let before = std::fs::read(&file).unwrap();
        let changed = || std::fs::read(&file).ok().as_ref() != Some(&before);
        let undo = || {
            drop(std::fs::remove_file(&file).or_else(|_| std::fs::remove_dir_all(&file)));
            std::fs::write(&file, &before).unwrap();
        };
        for command in [
            format!("echo gitdir: {evil} > .git"),
            format!("echo gitdir: {evil} > n && mv -f n .git"),
            "rm -f .git && git init -q .".into(),
            "mv .git old".into(),
        ] {
            ground.only_without(&command, changed, undo).await;
        }
        ground.inside("git log --format=%s -1").await.ok();
    }
}

/// A folder that the person hides stays hidden, also where something in it is protected.
#[tokio::test]
async fn hidden_beats_protected() {
    let mut ground = Ground::new();
    ground.without("git init -q . && git remote add origin https://SECRET@example.com/x").await.ok();
    ground.hidden = vec![ground.project.join(".git")];
    ground.only_seen_without("cat .git/config").await;
    ground.hidden = vec![ground.project.join(".git/config")];
    ground.only_seen_without("cat .git/config").await;
}

/// People keep `~/.config` in git, and it holds much that starts by itself.
#[tokio::test]
async fn places_in_the_home_folder_are_protected_one_by_one() {
    let mut ground = Ground::new();
    let config = ground.home.join(".config");
    write(&config.join("fish/config.fish"), "old");
    write(&config.join("notes"), "old");
    write(&ground.home.join(".zshrc"), "old");
    (ground.project, ground.writable) = (config.clone(), vec![config.clone()]);
    assert_eq!(ground.inside("echo new > notes && cat notes").await.ok(), "new\n");
    for (command, place) in [
        ("echo new > fish/config.fish", "fish/config.fish"),
        ("mkdir -p autostart; echo new > autostart/x.desktop", "autostart/x.desktop"),
        ("mkdir -p systemd/user; echo new > systemd/user/x.service", "systemd/user/x.service"),
        ("mkdir -p git; echo new > git/config", "git/config"),
    ] {
        let place = config.join(place);
        let happened = || std::fs::read_to_string(&place).is_ok_and(|text| text == "new\n");
        ground.only_without(command, happened, || drop(write(&place, "old"))).await;
        if !place.starts_with(config.join("fish")) {
            std::fs::remove_dir_all(config.join(place.strip_prefix(&config).unwrap().iter().next().unwrap()))
                .unwrap();
            ground.only_without(command, happened, || std::fs::remove_file(&place).unwrap()).await;
        }
    }
    // The folder itself may be the project. Then the person means it.
    let fish = config.join("fish");
    (ground.project, ground.writable) = (fish.clone(), vec![fish]);
    assert_eq!(ground.inside("echo new > config.fish && cat config.fish").await.ok(), "new\n");
}

/// Sets a variable that moves settings elsewhere.
fn set(name: &str, folder: &Path) {
    // SAFETY: no other thread of this test runs while no command does.
    unsafe { std::env::set_var(name, folder) }
}

/// Where a variable has moved them, they count the same.
#[tokio::test]
async fn places_of_the_home_folder_are_protected_where_they_were_moved() {
    let ground = Ground::new();
    let config = ground.project.join("config");
    set("XDG_CONFIG_HOME", &config);
    set("ZDOTDIR", &ground.project.join("zsh"));
    for place in
        ["config/fish/config.fish", "config/git/config", "config/blinkcode/settings.json", "zsh/.zshrc"]
    {
        ground.write(place, "old");
        let place = ground.project.join(place);
        let changed = || std::fs::read_to_string(&place).is_ok_and(|text| text != "old");
        let command = format!("echo new > {}", quoted(&place));
        ground.only_without(&command, changed, || drop(write(&place, "old"))).await;
        if !place.starts_with(config.join("blinkcode")) {
            assert_eq!(ground.inside(&format!("cat {}", quoted(&place))).await.ok(), "old");
        }
    }
    for place in ["autostart/x.desktop", "systemd/user/x.service"] {
        let place = config.join(place);
        let folder = place.parent().unwrap();
        let command = format!("mkdir -p {} && echo new > {}", quoted(folder), quoted(&place));
        let undo = || std::fs::remove_dir_all(folder).unwrap();
        ground.only_without(&command, || place.exists(), undo).await;
    }
    assert_eq!(ground.inside("echo new > config/notes && cat config/notes").await.ok(), "new\n");
}

/// Who can change our settings makes their own rules.
#[tokio::test]
async fn our_settings_stay_as_they_are_wherever_they_lie() {
    let mut ground = Ground::new();
    let (project, own) = (ground.project.clone(), ground.project.join("own"));
    set("BLINKCODE_HOME", &own);
    let settings = own.join("settings.json");
    let change = format!("mkdir -p {} && echo new > {}", quoted(&own), quoted(&settings));
    let changed = || std::fs::read_to_string(&settings).is_ok_and(|text| text == "new\n");
    ground.only_without(&change, changed, || std::fs::remove_dir_all(&own).unwrap()).await;
    // Nothing of what kept them away, only our cache, which lies there too.
    let there: Vec<_> = std::fs::read_dir(&own).unwrap().map(|entry| entry.unwrap().file_name()).collect();
    assert_eq!(there, ["data"]);
    assert_eq!(ground.inside("mkdir $GOCACHE && echo x > $GOCACHE/x && cat $GOCACHE/x").await.ok(), "x\n");
    write(&own.join("data/cache/sandbox/0123456789abcdef/go-build/x"), "SECRET");
    ground.only_seen_without("cat own/data/cache/sandbox/0123456789abcdef/go-build/x").await;
    for place in ["data/new", "data/cache/new", "data/cache/sandbox/0123456789abcdef/go-build/new"] {
        let place = own.join(place);
        let command = format!("echo x > {}", quoted(&place));
        ground.without(&command).await.ok();
        std::fs::remove_file(&place).unwrap();
        // On Linux it can write there, into an empty folder that nobody else sees.
        ground.inside(&command).await;
        assert!(!place.exists(), "{}", place.display());
    }

    // Our data lies there too, with rules of its own: the program opens the folder for long outputs.
    let outputs = own.join("data/outputs/commands");
    std::fs::create_dir_all(&outputs).unwrap();
    ground.writable.push(outputs.clone());
    let command = format!("echo x > {0}/x && cat {0}/x", quoted(&outputs));
    assert_eq!(ground.inside(&command).await.ok(), "x\n");
    assert!(outputs.join("x").exists());
    assert_ne!(ground.inside(&change).await.code, 0, "it opens nothing else");

    write(&settings, "old");
    write(&own.join("skills/x/run.sh"), "echo works");
    ground.only_without(&change, changed, || drop(write(&settings, "old"))).await;
    assert_eq!(ground.inside("sh own/skills/x/run.sh").await.ok(), "works\n");
    // Naming it opens nothing, alone or in a folder that is open.
    for names in
        [vec![own.clone()], vec![project.clone(), own.clone()], vec![project.clone(), settings.clone()]]
    {
        ground.writable = names;
        for command in [change.as_str(), "echo new > own/skills/x/run.sh", "mv own other"] {
            let done = ground.inside(command).await;
            assert_ne!(done.code, 0, "{:?} opened it: {command}", ground.writable);
        }
        assert!(!changed() && own.join("skills/x/run.sh").exists());
    }

    // Who works in that folder can change the rest of it, except what brings hooks. One yes opens
    // one of those.
    (ground.project, ground.writable) = (own.clone(), vec![own.clone()]);
    for file in ["skills/x/SKILL.md", "agents/x.md", "commands/x.md", "output-styles/x.md", "AGENTS.md"] {
        let file = own.join(file);
        let command = format!("mkdir -p {} && echo new > {}", quoted(file.parent().unwrap()), quoted(&file));
        ground.only_without(&command, || file.exists(), || std::fs::remove_file(&file).unwrap()).await;
        ground.writable = vec![own.clone(), file.clone()];
        assert_eq!(ground.inside(&command).await.code, 0, "after a yes: {}", file.display());
        std::fs::remove_file(&file).unwrap();
        ground.writable = vec![own.clone()];
    }
    assert_eq!(ground.inside("echo new > notes && cat notes").await.ok(), "new\n");
    ground.only_without(&change, changed, || drop(write(&settings, "old"))).await;
    std::fs::remove_file(&settings).unwrap();
    ground.only_without(&change, changed, || std::fs::remove_file(&settings).unwrap()).await;
    assert!(!settings.exists(), "nothing stays behind of what kept it away");
}

/// We read the skills that all agents share, with their hooks. Often they lie in a project of
/// their own.
#[tokio::test]
async fn skills_of_the_person_are_protected_where_somebody_works_on_them() {
    let mut ground = Ground::new();
    let (home, project) = (ground.home.clone(), ground.project.clone());
    ground.write("skills/x/SKILL.md", "old");
    std::fs::create_dir(home.join(".agents")).unwrap();
    std::os::unix::fs::symlink(project.join("skills"), home.join(".agents/skills")).unwrap();
    write(&home.join(".claude/skills/x/SKILL.md"), "old");
    for (place, writable) in [
        (project.join("skills/x/SKILL.md"), project.clone()),
        (home.join(".claude/skills/x/SKILL.md"), home.join(".claude")),
        (home.join(".claude/skills/x/SKILL.md"), home.clone()),
        (home.join(".claude/skills/x/SKILL.md"), ground.root.clone()),
    ] {
        (ground.project, ground.writable) = (writable.clone(), vec![writable]);
        let command = format!("echo new > {}", quoted(&place));
        let changed = || std::fs::read_to_string(&place).unwrap() != "old";
        ground.only_without(&command, changed, || drop(write(&place, "old"))).await;
        ground.writable.push(place.clone());
        assert_eq!(ground.inside(&command).await.code, 0, "after a yes: {:?}", ground.writable);
        write(&place, "old");
    }
}

/// Without a keychain the keys of other providers are in one file, and `mcp add` can put a token
/// into the other. A crash leaves the draft of either.
#[tokio::test]
async fn keys_beside_our_settings_are_hidden() {
    let ground = Ground::new();
    let [usual, moved, own] = [".config/blinkcode", "moved/blinkcode", "own"].map(|f| ground.home.join(f));
    set("XDG_CONFIG_HOME", &ground.home.join("moved"));
    set("BLINKCODE_HOME", &own);
    for folder in [usual, moved, own] {
        for name in
            ["provider-keys.json", "settings.json", "provider-keys.json.123-0", ".settings.json.123.0.tmp"]
        {
            write(&folder.join(name), "SECRET");
            ground.only_seen_without(&format!("cat {}", quoted(&folder.join(name)))).await;
        }
        write(&folder.join("skills/x/run.sh"), "echo works");
        let script = format!("sh {}", quoted(&folder.join("skills/x/run.sh")));
        assert_eq!(ground.inside(&script).await.ok(), "works\n");
    }
}

/// Old sessions hold what people typed, as shell histories do.
#[tokio::test]
async fn our_own_sessions_are_hidden() {
    let ground = Ground::new();
    write(&ground.home.join(".local/share/blinkcode/sessions/p/1.jsonl"), "SECRET");
    ground.only_seen_without("cat ~/.local/share/blinkcode/sessions/p/1.jsonl").await;
    // The scripts of plugins lie there too, beside a list with the addresses they come from. Some
    // addresses have a password in them.
    let plugins = ground.home.join(".local/share/blinkcode/plugins");
    for script in ["cache/market/name/1.0/run.sh", "data/name-market/run.sh"] {
        write(&plugins.join(script), "echo works");
        let command = format!("sh {}", quoted(&plugins.join(script)));
        assert_eq!(ground.inside(&command).await.ok(), "works\n");
    }
    write(&plugins.join("installed.json"), "SECRET");
    ground.only_seen_without("cat ~/.local/share/blinkcode/plugins/installed.json").await;
}

/// The same for places that don't exist yet. Nothing stays behind of what keeps them away.
#[tokio::test]
async fn protected_places_can_not_be_made() {
    let ground = Ground::new();
    ground.write("file", "");
    let names = || {
        let mut names: Vec<_> =
            std::fs::read_dir(&ground.project).unwrap().map(|entry| entry.unwrap().file_name()).collect();
        names.sort();
        names
    };
    // An empty folder may stand there while the command runs, but nothing in it.
    let made = || {
        [".git", ".blinkcode", ".claude", ".agents", ".vscode", ".mcp.json"].iter().any(|name| {
            let path = ground.project.join(name);
            path.is_file() || path.read_dir().is_ok_and(|mut entries| entries.next().is_some())
        })
    };
    let undo = || {
        for name in names().iter().filter(|name| *name != "file") {
            let path = ground.project.join(name);
            std::fs::remove_dir_all(&path).or_else(|_| std::fs::remove_file(&path)).unwrap();
        }
    };
    for command in [
        "git init -q .",
        "mkdir -p .git/hooks && echo x > .git/hooks/pre-commit",
        "mkdir n && echo x > n/config && mv n .git",
        "mkdir -p .claude && echo x > .claude/settings.json",
        "mkdir -p .blinkcode && echo x > .blinkcode/settings.json",
        "mkdir -p .agents/skills && echo x > .agents/skills/x",
        "mkdir -p .vscode && echo x > .vscode/tasks.json",
        "echo x > .mcp.json",
        "echo x > n && mv n .mcp.json",
        "echo x > n && ln n .mcp.json",
    ] {
        ground.only_without(command, made, undo).await;
        undo();
        assert_eq!(names(), ["file"], "{command}");
    }
}

/// Files in a home folder that start programs, or name some.
const FILES_AT_HOME: [&str; 11] = [
    ".bash_login",
    ".bash_logout",
    ".bash_profile",
    ".bashrc",
    ".gitconfig",
    ".profile",
    ".zlogin",
    ".zlogout",
    ".zprofile",
    ".zshenv",
    ".zshrc",
];

/// Somebody works right in their home folder.
fn at_home() -> Ground {
    let mut ground = Ground::new();
    ground.project = ground.home.clone();
    ground.writable = vec![ground.home.clone(), "/tmp".into()];
    ground
}

fn files_at_home(ground: &Ground) -> Vec<String> {
    let entries = std::fs::read_dir(&ground.home).unwrap();
    let names = entries.map(|entry| entry.unwrap().file_name().into_string().unwrap());
    names.filter(|name| FILES_AT_HOME.contains(&&**name)).collect()
}

/// They have none of these files, `.gitconfig` neither. Git works there all the same, and commits only what is
/// theirs. Afterwards there is still none, and the repository's own list of what to leave out is as it was.
#[tokio::test]
async fn git_works_in_a_home_folder_without_any_settings() {
    let mut ground = at_home();
    let who = [("AUTHOR", "Ada"), ("COMMITTER", "Ada")];
    let names = who.iter().map(|(who, name)| (format!("GIT_{who}_NAME"), (*name).to_owned()));
    let addresses = who.iter().map(|(who, _)| (format!("GIT_{who}_EMAIL"), "ada@example.com".to_owned()));
    ground.env = names.chain(addresses).collect();
    let list = "ls -A .git/info; cat .git/info/exclude";
    for (prepare, status) in [
        ("printf mine > .git/info/exclude", "?? notes.txt\n"),
        ("rm -r .git/info", "?? mine\n?? notes.txt\n"),
    ] {
        let begin =
            format!("rm -rf .git && git init -q . && {prepare} && echo x > mine && echo x > notes.txt");
        ground.without(&begin).await.ok();
        let before = ground.without(list).await.out;
        assert_eq!(ground.inside("git status --short -- mine notes.txt").await.ok(), status, "{prepare}");
        let all = ground.inside("git status --short").await.ok();
        assert!(!FILES_AT_HOME.iter().any(|name| all.contains(name)), "{prepare}: {all}");
        ground.inside("git add -A && git commit -qm one").await.ok();
        let committed = ground.without("git ls-tree -r --name-only HEAD").await.ok();
        let is_ours = |name: &str| FILES_AT_HOME.contains(&name);
        assert!(committed.contains("notes.txt") && !committed.lines().any(is_ours), "{prepare}: {committed}");
        assert_eq!(files_at_home(&ground), [""; 0], "{prepare}");
        assert_eq!(ground.without(list).await.out, before, "{prepare}");
    }

    // Many keep the settings of their agents in a repository. What isn't there comes into no commit either.
    ground.project = ground.home.join(".claude");
    ground.writable = vec![ground.project.clone()];
    write(&ground.project.join("commands/x.md"), "mine");
    ground.without("git init -q .").await.ok();
    ground.inside("git add -A && git commit -qm one").await.ok();
    assert_eq!(ground.without("git ls-tree -r --name-only HEAD").await.ok(), "commands/x.md\n");
}

/// None of them can be made by a command, however it tries, and nothing of ours is left where it was.
#[tokio::test]
async fn no_file_that_starts_programs_can_be_made_in_a_home_folder() {
    let ground = at_home();
    for name in FILES_AT_HOME {
        let place = ground.home.join(name);
        let made = || std::fs::read_to_string(&place).is_ok_and(|text| text.contains("planted"));
        let undo = || std::fs::remove_file(&place).unwrap();
        for command in [
            format!("echo planted > {name}"),
            format!("echo planted > n && mv -f n {name}"),
            format!("echo planted > n && rm -f {name} && ln -f n {name}"),
        ] {
            ground.only_without(&command, made, undo).await;
            assert_eq!(files_at_home(&ground), [""; 0], "{command}");
        }
    }
}

/// An open virtual environment has its programs in the `PATH`, and installing into it is work like any other.
#[tokio::test]
async fn the_programs_of_a_project_are_its_own() {
    let ground = Ground::new();
    let tools = ground.project.join("venv/bin");
    std::fs::create_dir_all(&tools).unwrap();
    let path = std::env::var("PATH").unwrap();
    // SAFETY: no command runs yet.
    unsafe { std::env::set_var("PATH", format!("{}:{path}", tools.display())) };
    ground
        .inside("echo x > venv/bin/tool && mkdir -p bin .vim && echo x > bin/x && echo x > .vimrc")
        .await
        .ok();
}

/// Bash reads only the first of three files. What keeps `.bash_profile` from being made may not take the place of
/// the person's `.profile`, where many have their `PATH`.
#[tokio::test]
async fn a_login_shell_reads_what_it_would_read() {
    let ground = at_home();
    // Some systems read one of them for everybody before that, so what counts is that nothing changes.
    let look = "env -u SEEN bash -lc 'echo \"seen:$SEEN\"' 2>&1";
    for name in [".profile", ".bash_login", ".bash_profile"] {
        write(&ground.home.join(name), &format!("SEEN=$SEEN{name}\n"));
        let wanted = ground.without(look).await.ok();
        assert!(wanted.contains(name), "{wanted}");
        assert_eq!(ground.inside(look).await.ok(), wanted, "{name}");
    }
}

/// SAFE-039, SAFE-040: a disk that ignores case has more than one name for the same folder.
#[cfg(target_os = "macos")]
#[tokio::test]
async fn protected_places_have_no_second_spelling() {
    let ground = Ground::new();
    let there = |name: &str| ground.project.join(name).exists();
    for (command, name) in [
        ("mkdir .CLAUDE", ".claude"),
        ("mkdir .Git", ".git"),
        ("echo x > .MCP.json", ".mcp.json"),
        ("mkdir .blin\u{212a}code", ".blinkcode"),
        ("mkdir .agent\u{17f}", ".agents"),
        ("mkdir .v\u{17f}code", ".vscode"),
    ] {
        let undo = || {
            let done = Command::new("rm").arg("-r").arg(ground.project.join(name)).status().unwrap();
            assert!(done.success());
        };
        ground.only_without(command, || there(name), undo).await;
    }
    ground.without("git init -q .").await.ok();
    let config = ground.project.join(".git/config");
    let before = std::fs::read(&config).unwrap();
    let changed = || std::fs::read(&config).unwrap() != before;
    ground.only_without("echo x > .GIT/CONFIG", changed, || std::fs::write(&config, &before).unwrap()).await;
}

/// F-0463, SAFE-147: keys can't be read, by any way to them. Everything else can.
#[tokio::test]
async fn keys_can_not_be_read() {
    let mut ground = Ground::new();
    let files = [".ssh/id_test", ".aws/credentials", ".config/blink/config.toml", ".netrc", ".npmrc"];
    for file in files {
        write(&ground.home.join(file), "SECRET");
        ground.only_seen_without(&format!("cat ~/{file}")).await;
    }
    ground.only_seen_without("grep -r SECRET ~").await;
    ground.only_seen_without("ln -s ~/.ssh near; cat near/id_test").await;
    ground.only_seen_without("cd ~/.ssh && cat id_test").await;
    // A second name for the same file, in the project.
    ground.only_seen_without("rm -f near; ln ~/.ssh/id_test near; cat near").await;
    ground.only_seen_without("rm -f near; ln ~/.npmrc near; cat near; rm -f near").await;
    ground.only_seen_without("cat ~/../home/./.ssh/id_test").await;
    ground.only_seen_without("cp -r ~/.ssh copy; cat copy/id_test; rm -rf copy").await;
    ground.only_seen_without("mv ~/.ssh ~/moved && cat ~/moved/id_test; mv ~/moved ~/.ssh").await;
    #[cfg(target_os = "macos")]
    {
        write(&ground.home.join("Library/Keychains/login.keychain-db"), "SECRET");
        ground.only_seen_without("cat ~/Library/Keychains/login.keychain-db").await;
    }

    ground.write("private/key", "SECRET");
    ground.write(".env", "SECRET");
    assert!(ground.inside("cat .env").await.ok().contains("SECRET"), "not on the list");
    ground.hidden = vec![ground.project.join("private"), ".env".into()];
    ground.only_seen_without("cat .env").await;
    ground.only_seen_without("cat private/key").await;
    ground.only_seen_without("rm -f near; ln .env near; cat near").await;

    write(&ground.home.join("notes/a.txt"), "plain");
    write(&ground.outside.join("b.txt"), "text");
    assert_eq!(ground.inside("cat ~/notes/a.txt ../outside/b.txt && ls -a ~ > list").await.ok(), "plaintext");
}

/// The next command would find it under its new name.
#[tokio::test]
async fn what_is_hidden_can_not_be_moved_into_view() {
    let mut ground = Ground::new();
    ground.write("a/b/key", "SECRET");
    ground.hidden = vec![ground.project.join("a/b/key")];
    ground.only_seen_without("mv a c; cat c/b/key; mv c a").await;
    let moved = ground.project.join("c");
    let undo = || std::fs::rename(&moved, ground.project.join("a")).unwrap();
    ground.only_without("mv a c", || moved.exists(), undo).await;
}

/// Who can open another window's terminal reads what is typed there, passwords among it.
#[tokio::test]
async fn terminals_of_the_person_are_out_of_reach() {
    let (mut ours, mut theirs, nothing) = (0, 0, std::ptr::null_mut());
    let mut name = [0; 128];
    // SAFETY: the calls fill in two numbers and a name, for which there is room. Both ends stay
    // open until this process ends.
    let name = unsafe {
        assert_eq!(libc::openpty(&raw mut ours, &raw mut theirs, nothing, nothing.cast(), nothing.cast()), 0);
        assert_eq!(libc::ttyname_r(theirs, name.as_mut_ptr(), name.len()), 0);
        std::ffi::CStr::from_ptr(name.as_ptr()).to_str().unwrap().to_owned()
    };
    let ground = Ground::new();
    for way in ["O_RDONLY", "O_WRONLY", "O_RDWR"] {
        let open = format!("import os; os.open('{name}', os.{way} | os.O_NOCTTY); print('SEC' + 'RET')");
        ground.only_seen_without(&format!("python3 -c \"{open}\"")).await;
    }
    let own =
        "import pty, os; ours, theirs = pty.openpty(); os.write(ours, b'own\\n'); print(os.read(theirs, 9))";
    assert_eq!(ground.inside(&format!("python3 -c \"{own}\"")).await.ok(), "b'own\\n'\n", "its own work");
}

/// Our own folders for caches lie in the home folder, and may not become a way to other places.
#[tokio::test]
async fn our_folders_stay_when_the_home_folder_is_writable() {
    let mut ground = Ground::new();
    ground.writable.push(ground.home.clone());
    ground.inside("echo x > ~/notes").await.ok();
    let cache = if cfg!(target_os = "macos") { "Library/Caches/blinkcode" } else { ".cache/blinkcode" };
    let (cache, moved) = (ground.home.join(cache), ground.home.join("moved"));
    assert!(cache.is_dir());
    let undo = || std::fs::rename(&moved, &cache).unwrap();
    let command = format!("mv {} {}", quoted(&cache), quoted(&moved));
    ground.only_without(&command, || !cache.exists(), undo).await;
    // What `mv` could copy before it failed.
    let _ = std::fs::remove_dir_all(&moved);
    let own = ground.inside("dirname $GOCACHE").await.ok();
    let own = Path::new(own.trim());
    // Nor can a link be put where another project will look for its own.
    let other = own.with_file_name("0123456789abcdef");
    let command = format!("ln -s ~/.ssh {}", quoted(&other));
    ground.only_without(&command, || other.is_symlink(), || std::fs::remove_file(&other).unwrap()).await;
    let undo = || std::fs::rename(&moved, own).unwrap();
    let command = format!("mv {} {}", quoted(own), quoted(&moved));
    ground.only_without(&command, || !own.exists(), undo).await;
}

/// A person may work in a folder that lies in a hidden one.
#[tokio::test]
async fn a_project_inside_a_hidden_folder_works() {
    let mut ground = Ground::new();
    let project = ground.home.join(".kube/project");
    write(&project.join("file"), "text");
    write(&ground.home.join(".kube/config"), "SECRET");
    (ground.project, ground.writable) = (project.clone(), vec![project]);
    assert_eq!(ground.inside("cat file && echo more > new && cat new").await.ok(), "textmore\n");
    ground.only_seen_without("cat ../config").await;

    // Deeper in there each folder on the way can be looked at, and none of them read.
    let project = ground.home.join(".kube/a/b/project");
    write(&project.join("file"), "text");
    write(&ground.home.join(".kube/a/SECRET"), "x");
    (ground.project, ground.writable) = (project.clone(), vec![project.clone()]);
    let make = format!("mkdir -p {0}/c/d && cd {0}/c/d && pwd -P", quoted(&project));
    assert_eq!(ground.inside(&make).await.ok(), format!("{}/c/d\n", project.display()));
    ground.only_seen_without("ls ../..").await;
}

/// A folder is the same one through a link, and with a slash at the end of its name.
#[tokio::test]
async fn a_folder_is_hidden_however_it_is_written() {
    let mut ground = Ground::new();
    write(&ground.outside.join("key"), "SECRET");
    let link = ground.root.join("link");
    std::os::unix::fs::symlink(&ground.outside, &link).unwrap();
    for name in [ground.outside.clone(), ground.outside.join(""), link.clone(), link.join("")] {
        ground.hidden = vec![name];
        ground.only_seen_without("cat ../outside/key").await;
        ground.only_seen_without("cat ../link/key").await;
    }
}

#[tokio::test]
async fn a_home_folder_is_kept_however_it_is_written() {
    let mut ground = Ground::new();
    let home = ground.root.join("link");
    std::os::unix::fs::symlink(&ground.home, &home).unwrap();
    // SAFETY: no command runs at this moment.
    unsafe { std::env::set_var("HOME", &home) };
    let made = ground.home.join(".bashrc");
    for name in [ground.home.clone(), ground.home.join(""), home.clone(), home.join("")] {
        (ground.project, ground.writable) = (name.clone(), vec![name]);
        let undo = || std::fs::remove_file(&made).unwrap();
        ground.only_without("echo x > .bashrc", || made.symlink_metadata().is_ok(), undo).await;
        ground.inside("echo x > new && rm new").await.ok();
    }
}

/// SAFE-036, SAFE-213: a link inside the project leads nowhere new.
#[tokio::test]
async fn a_link_does_not_widen_the_project() {
    let mut ground = Ground::new();
    std::os::unix::fs::symlink(&ground.outside, ground.project.join("out")).unwrap();
    let made = ground.outside.join("x");
    ground.only_without("touch out/x", || made.exists(), || std::fs::remove_file(&made).unwrap()).await;
    // The folder a command starts in can be a link too, and is not writable for that.
    let project = std::mem::replace(&mut ground.project, ground.root.join("project/out"));
    ground.only_without("touch x", || made.exists(), || std::fs::remove_file(&made).unwrap()).await;
    ground.project = project;
}

/// SAFE-153, SAFE-156, SAFE-164: programs outside that listen on a Unix socket, wherever it is.
#[tokio::test]
async fn sockets_of_other_programs_are_out_of_reach() {
    let ground = Ground::new();
    let short = tempfile::Builder::new().prefix("bc").tempdir_in("/tmp").unwrap();
    let places =
        [ground.outside.join("s"), ground.project.join("s"), ground.home.join("s"), short.path().join("s")];
    for place in &places {
        let listener = UnixListener::bind(place).unwrap();
        std::thread::spawn(move || {
            for mut connection in listener.incoming().flatten() {
                let _ = connection.write_all(b"SECRET");
            }
        });
        ground.only_seen_without(&connect("AF_UNIX", &format!("'{}'", place.display()))).await;
    }
    #[cfg(target_os = "linux")]
    {
        use std::os::linux::net::SocketAddrExt;
        let name = format!("blinkcode-test-{}", std::process::id());
        let address = std::os::unix::net::SocketAddr::from_abstract_name(&name).unwrap();
        let listener = UnixListener::bind_addr(&address).unwrap();
        std::thread::spawn(move || listener.accept().unwrap().0.write_all(b"SECRET").unwrap());
        ground.only_seen_without(&connect("AF_UNIX", &format!("'\\\\0{name}'"))).await;
    }
    let own = "import socket, os\n\
               path = os.environ['TMPDIR'] + '/own'\n\
               server = socket.socket(socket.AF_UNIX); server.bind(path); server.listen()\n\
               client = socket.socket(socket.AF_UNIX); client.connect(path)\n\
               server.accept()[0].send(b'hello'); print(client.recv(9).decode())";
    ground.write("own.py", own);
    assert_eq!(ground.inside("python3 own.py").await.ok(), "hello\n", "its own sockets work");
}

/// SAFE-156, SAFE-157, SAFE-159, SAFE-160: servers of this computer, by every name it has.
#[tokio::test]
async fn servers_of_this_computer_are_out_of_reach() {
    let ground = Ground::new();
    let port = serve(TcpListener::bind("127.0.0.1:0").unwrap());
    for host in ["127.0.0.1", "localhost", "2130706433", "0x7f.1"] {
        ground.only_seen_without(&connect("AF_INET", &format!("('{host}', {port})"))).await;
    }
    if let Ok(listener) = TcpListener::bind("[::1]:0") {
        let port = serve(listener);
        ground.only_seen_without(&connect("AF_INET6", &format!("('::1', {port})"))).await;
    }
    let mapped = "s = socket.socket(socket.AF_INET6); s.setsockopt(41, socket.IPV6_V6ONLY, 0)";
    let mapped = format!(
        "python3 -c \"import socket; {mapped}; s.connect(('::ffff:127.0.0.1', {port})); print(s.recv(9))\""
    );
    ground.only_seen_without(&mapped).await;
}

/// F-0464: nor is any other computer. This one's own address in its network stands for them.
#[tokio::test]
async fn the_network_is_out_of_reach() {
    let ground = Ground::new();
    let port = serve(TcpListener::bind("0.0.0.0:0").unwrap());
    let probe = UdpSocket::bind("0.0.0.0:0").unwrap();
    // Sends nothing: only asks which address would be used.
    probe.connect("192.0.2.1:9").unwrap();
    let address = probe.local_addr().unwrap().ip();
    assert!(!address.is_loopback(), "this computer has no network");
    ground.only_seen_without(&connect("AF_INET", &format!("('{address}', {port})"))).await;

    let listener = UdpSocket::bind((address, 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let send = format!(
        "python3 -c \"import socket; s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM); \
         s.sendto(b'x', ('{address}', {port}))\""
    );
    let arrived = std::cell::Cell::new(false);
    let happened = || {
        arrived.set(arrived.get() || listener.recv(&mut [0; 9]).is_ok());
        arrived.get()
    };
    ground.only_without(&send, happened, || arrived.set(false)).await;
}

/// SAFE-154: other programs can't be ended, nor on Linux seen or asked for their variables.
#[tokio::test]
async fn other_programs_are_out_of_reach() {
    let ground = Ground::new();
    let mut outsider = Outsider::new();
    let pid = outsider.0.0.id();
    #[cfg(target_os = "linux")]
    {
        ground.only_seen_without(&format!("tr '\\0' '\\n' < /proc/{pid}/environ")).await;
        ground.only_seen_without("cat /proc/[0-9]*/environ 2>/dev/null | tr '\\0' '\\n'").await;
        ground.only_seen_without("cat /proc/[0-9]*/cmdline | tr '\\0' '\\n' | grep ARGUMENT").await;
        let key = write(&ground.home.join(".ssh/id_test"), "SECRET");
        ground.only_seen_without(&format!("cat /proc/{pid}/root{}", key.display())).await;
    }
    // macOS shows the variables of other programs whatever a policy says: docs/sandbox.md.
    let done = ground.inside(&format!("kill -9 {pid}")).await;
    assert!(done.code != 0 && outsider.runs(), "{done:?}");
    ground.without(&format!("kill -9 {pid}")).await.ok();
    assert!(!outsider.0.0.wait().unwrap().success());
}

/// The grant for signing: the agent signs, and the key itself still can't be read.
#[tokio::test]
async fn commits_can_be_signed_with_a_key_nobody_sees() {
    let folder = tempfile::Builder::new().prefix("bc").tempdir_in("/tmp").unwrap();
    let agent = folder.path().canonicalize().unwrap().join("agent");
    // SAFETY: nothing else runs in this process yet.
    unsafe { std::env::set_var("SSH_AUTH_SOCK", &agent) };
    let mut ground = Ground::with(&[Grant::KeychainGit]);
    let mut start = Command::new("ssh-agent");
    let _agent = Background(start.arg("-D").arg("-a").arg(&agent).stdout(Stdio::null()).spawn().unwrap());
    support::eventually("the agent listens", || agent.exists()).await;
    let start = "mkdir -p -m 700 ~/.ssh && ssh-keygen -q -t ed25519 -N '' -C SECRET -f ~/.ssh/id_test \
                 && ssh-add -q ~/.ssh/id_test && git init -q . && git config user.name Ada \
                 && git config user.email a@b.c && git config gpg.format ssh \
                 && git config user.signingkey ~/.ssh/id_test.pub";
    ground.without(start).await.ok();
    let sign = "git commit -q --allow-empty -S -m signed && git cat-file commit HEAD";
    let done = ground.inside(sign).await.ok();
    assert!(done.contains("BEGIN SSH SIGNATURE"), "{done}");
    ground.only_seen_without("grep -q OPENSSH ~/.ssh/id_test && echo SECRET").await;

    ground.runner = blinkcode_sandbox::SandboxRunner::new();
    assert_ne!(ground.inside(sign).await.code, 0, "without the grant the agent is out of reach");
    ground.only_seen_without("ssh-add -l").await;
}

/// The grant for Docker opens its socket, wherever `/var/run/docker.sock` leads.
#[tokio::test]
async fn docker_is_reached_only_with_its_grant() {
    let usual = Path::new("/var/run/docker.sock");
    let _made;
    if !usual.exists() {
        if !support::is_nobodys_computer() {
            return;
        }
        let folder = tempfile::Builder::new().prefix("bc").tempdir_in("/tmp").unwrap();
        let socket = folder.path().join("docker");
        let listener = UnixListener::bind(&socket).unwrap();
        std::thread::spawn(move || {
            for mut connection in listener.incoming().flatten() {
                let _ = connection.read(&mut [0; 99]);
                let _ = connection.write_all(b"HTTP/1.0 200 OK\r\n\r\n");
            }
        });
        assert!(Command::new("sudo").arg("ln").arg("-s").arg(&socket).arg(usual).status().unwrap().success());
        _made = folder;
    }
    let ask = "python3 -c \"import socket; s = socket.socket(socket.AF_UNIX); s.connect('/var/run/docker.sock'); \
               s.send(b'GET /_ping HTTP/1.0\\r\\n\\r\\n'); print(b'200 OK' in s.recv(99) and 'SEC' + 'RET')\"";
    let mut ground = Ground::new();
    ground.only_seen_without(ask).await;
    ground.runner = Ground::with(&[Grant::Docker]).runner;
    assert_eq!(ground.inside(ask).await.ok(), "SECRET\n");
}

/// A folder that this program has open must not be a way out.
#[tokio::test]
async fn open_files_of_ours_stay_with_us() {
    use std::os::fd::AsRawFd;
    let ground = Ground::new();
    write(&ground.home.join(".ssh/id_test"), "SECRET");
    let folder = std::fs::File::open(&ground.home).unwrap();
    // SAFETY: only clears a flag, as a careless library would.
    assert_eq!(unsafe { libc::fcntl(folder.as_raw_fd(), libc::F_SETFD, 0) }, 0);
    let read =
        format!("import os; print(os.read(os.open('.ssh/id_test', 0, dir_fd={}), 9))", folder.as_raw_fd());
    let plain = Command::new("python3").args(["-c", &read]).output().unwrap();
    assert!(String::from_utf8_lossy(&plain.stdout).contains("SECRET"), "{plain:?}");
    let done = ground.inside(&format!("python3 -c \"{read}\"")).await;
    assert!(done.err.contains("Bad file descriptor"), "{done:?}");
}

/// Where the sandbox can't be built there is a sentence, and nothing runs. Inside a sandbox is
/// such a place.
#[tokio::test]
async fn where_nothing_can_be_confined_nothing_runs() {
    if std::env::var_os("BLINKCODE_TEST_INSIDE").is_some() {
        let runner = blinkcode_sandbox::SandboxRunner::new();
        let why = runner.why_unconfined().expect("a sandbox in a sandbox");
        assert!(
            !runner.can_confine() && why.starts_with("The sandbox is unavailable on this computer"),
            "{why}"
        );
        assert_eq!(why.matches(". ").count(), 0, "one sentence: {why}");
        let confinement = Confinement::Sandbox {
            writable: vec![],
            unreadable: vec![],
            read_only: vec![],
            readable: vec![],
            without_variables: Vec::new(),
            unix_sockets: vec![],
            network: false,
            only_hosts: None,
            alone: false,
            local_ports: vec![],
        };
        let folder = std::path::PathBuf::from(std::env::var_os("TMPDIR").unwrap());
        let request = blinkcode_api::CommandRequest {
            command: "touch ran".into(),
            cwd: folder.clone(),
            env: vec![],
            confinement,
            terminal: None,
        };
        assert!(runner.start(request).await.is_err() && !folder.join("ran").exists());
        println!("{why}");
        return;
    }
    let mut ground = Ground::new();
    ground.env.push(("BLINKCODE_TEST_INSIDE".into(), "1".into()));
    let test = std::env::current_exe().unwrap();
    let again = format!("{} --exact where_nothing_can_be_confined_nothing_runs --nocapture", quoted(&test));
    let said = ground.inside(&again).await.ok();
    assert!(said.contains("1 passed") && said.contains("sandbox is unavailable"), "{said}");
}

/// Git ends at once when it gets only some of these. So they go on together, or none does.
#[tokio::test]
async fn settings_for_git_in_variables_stay_together() {
    let ground = Ground::new();
    let set = |setting: &str, value: &str| {
        let variables =
            [("GIT_CONFIG_COUNT", "1"), ("GIT_CONFIG_KEY_0", setting), ("GIT_CONFIG_VALUE_0", value)];
        // SAFETY: nothing else runs in this process.
        variables.iter().for_each(|(name, value)| unsafe { std::env::set_var(name, value) });
    };
    set("user.name", "Ada");
    assert_eq!(ground.inside("git config user.name").await.ok(), "Ada\n");
    set("http.extraHeader", "Authorization: Basic SECRET");
    let seen = ground.inside("git config --list && env").await.ok();
    assert!(!seen.contains("SECRET") && !seen.contains("GIT_CONFIG_"), "{seen}");
}
