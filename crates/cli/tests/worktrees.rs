//! `--worktree`: the real program, a real Git, and a project that somebody else could have made.

#![allow(clippy::unwrap_used, reason = "a test may panic")]

mod support;

#[cfg(unix)]
use std::os::unix::fs::{PermissionsExt, symlink};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

use blinkcode_testkit::{Answers, Key, Reply, Terminal, TerminalOptions, look::is_idle};
use serde_json::{Value, json};
use support::{calls::*, *};
use tokio::sync::Barrier;

/// A project called `app` with one commit, in a folder where no command may write by itself.
struct Shop {
    stage: Stage,
    app: PathBuf,
}

fn git(folder: &Path, args: &[&str]) -> String {
    let mut git = std::process::Command::new("git");
    git.args(args).current_dir(folder).env("GIT_CONFIG_GLOBAL", "/dev/null");
    git.env("GIT_CONFIG_NOSYSTEM", "1").env("GIT_ALLOW_PROTOCOL", "file");
    let done = git.output().unwrap();
    assert!(done.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&done.stderr));
    String::from_utf8(done.stdout).unwrap().trim_end().to_owned()
}

fn begin(folder: &Path) {
    fs::create_dir_all(folder).unwrap();
    git(folder, &["init", "-q", "-b", "main"]);
    git(folder, &["config", "user.name", "Somebody"]);
    git(folder, &["config", "user.email", "somebody@example.com"]);
}

fn commit(folder: &Path, name: &str, content: &str) {
    fs::write(folder.join(name), content).unwrap();
    git(folder, &["add", name]);
    git(folder, &["commit", "-q", "-m", name]);
}

/// The one true name of a folder, as the program shows it.
fn real(folder: &Path) -> PathBuf {
    let real = folder.canonicalize().unwrap();
    real.to_str().unwrap().strip_prefix(r"\\?\").map(PathBuf::from).unwrap_or(real)
}

impl Shop {
    async fn new() -> Self {
        let mut stage = Stage::new([]).await;
        let place = || tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
        (stage.home, stage.project) = (place(), place());
        let app = real(stage.project.path()).join("app");
        begin(&app);
        commit(&app, "price.txt", "10\n");
        Self { stage, app }
    }

    fn trees(&self) -> PathBuf {
        self.app.with_file_name("app-worktrees")
    }

    fn command(&self, args: &[&str]) -> tokio::process::Command {
        let mut command = self.stage.command(args);
        command.current_dir(&self.app).env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1");
        command
    }

    async fn run(&self, args: &[&str]) -> Ended {
        self.stage.end(self.command(args), None).await
    }

    /// A session on a terminal.
    fn open(&self, args: &[&str]) -> Terminal {
        let terminal = self.start(args);
        terminal.wait_until("an empty prompt", is_idle).unwrap();
        terminal
    }

    fn start(&self, args: &[&str]) -> Terminal {
        let given = self.command(&[]);
        let env = given.as_std().get_envs();
        let env =
            env.filter_map(|(name, value)| Some((name.to_str()?.into(), value?.to_str()?.into()))).collect();
        let options = TerminalOptions {
            program: env!("CARGO_BIN_EXE_blinkcode").into(),
            args: args.iter().map(|&arg| arg.to_owned()).collect(),
            cwd: self.app.clone(),
            env,
            rows: 40,
            cols: 200,
        };
        Terminal::start_with(options, Answers::modern("rgb:d9/dc/e3", "rgb:0e/10/15")).unwrap()
    }

    /// A run in the worktree `name` in which the model makes these calls.
    async fn work(&self, name: &str, more: &[&str], calls: &[(&str, Value)]) -> Ended {
        plan(&self.stage, calls);
        let ended = self.run(&[&["-p", "go", "--worktree", name][..], more].concat()).await;
        assert_eq!(ended.code, Some(0), "{}", ended.stderr);
        ended
    }

    /// Does `what` while a session is at work, and lets it come to its end after that.
    async fn during<T>(
        &self,
        mut session: tokio::process::Command,
        what: impl AsyncFnOnce() -> T,
    ) -> (Ended, T) {
        let gate = Arc::new(Barrier::new(2));
        let before = self.stage.asked().len();
        self.stage.model.push(Reply::text("Done.").waits_at(&gate));
        let child = session.spawn().unwrap();
        self.stage.until_asked(before + 1).await;
        let done = what().await;
        gate.wait().await;
        let ended = ended(child).await;
        assert_eq!(ended.code, Some(0), "{}", ended.stderr);
        (ended, done)
    }

    /// The same in the worktree `name`, with its folder.
    async fn meanwhile(&self, name: &str, more: &[&str], what: impl FnOnce(&Path)) -> Ended {
        let tree = self.trees().join(name);
        let session = self.command(&[&["-p", "go", "--worktree", name][..], more].concat());
        self.during(session, async || what(&tree)).await.0
    }

    fn has_branch(&self, name: &str) -> bool {
        !git(&self.app, &["branch", "--list", name]).is_empty()
    }

    /// What the model reads about where it is, in its last request.
    fn place_sent(&self) -> String {
        let asked = self.stage.asked().pop().unwrap();
        text_of(asked["messages"].as_array().unwrap().iter().find(|one| one["role"] == "user").unwrap())
    }
}

fn write(path: &Path, content: &str) -> (&'static str, Value) {
    ("Write", json!({"file_path": path, "content": content}))
}

fn read(path: &str) -> (&'static str, Value) {
    ("Read", json!({"file_path": path}))
}

#[cfg(unix)]
fn bash(command: &str) -> (&'static str, Value) {
    ("Bash", json!({"command": command}))
}

const EDITS: &[&str] = &["--permission-mode", "acceptEdits"];

/// F-0273, AGENT-140, AGENT-144: from the commit where the person is, on a branch of its own. The
/// main folder and what isn't committed in it stay as they were.
#[tokio::test]
async fn a_session_works_on_a_branch_and_in_a_folder_of_its_own() {
    let shop = Shop::new().await;
    git(&shop.app, &["switch", "-q", "-c", "feat"]);
    commit(&shop.app, "price.txt", "11\n");
    fs::write(shop.app.join("draft.txt"), "mine\n").unwrap();
    let tree = shop.trees().join("fix");
    let calls = [read("price.txt"), write(Path::new("new.txt"), "12\n")];
    let ended = shop.work("fix", &[EDITS, &["-o", "answer.txt"]].concat(), &calls).await;

    assert!(results(&shop.stage)[0].contains("11"), "it starts from the branch of the person");
    assert!(shop.place_sent().contains(&tree.display().to_string()), "{}", shop.place_sent());
    assert_eq!(fs::read_to_string(tree.join("new.txt")).unwrap(), "12\n");
    assert_eq!(git(&tree, &["branch", "--show-current"]), "blinkcode/fix");
    assert_eq!(git(&shop.app, &["branch", "--show-current"]), "feat");
    assert_eq!(git(&shop.app, &["status", "--porcelain"]), "?? answer.txt\n?? draft.txt");
    assert_eq!(
        fs::read_to_string(shop.app.join("answer.txt")).unwrap().trim(),
        "Done.",
        "-o is meant from here"
    );
    for words in [
        "Working in the new worktree fix:",
        "(feat)",
        "stays there: draft.txt",
        "has 1 file without a commit",
    ] {
        assert!(ended.stderr.contains(words), "{words:?} is missing in {}", ended.stderr);
    }

    // The name again leads back, and the session goes on there.
    let ended = shop.work("fix", &["--continue"], &[read("new.txt")]).await;
    assert!(ended.stderr.contains("Back in the worktree fix"), "{}", ended.stderr);
    assert!(results(&shop.stage).last().unwrap().contains("12"));

    // Names that are taken by others stay with them.
    fs::create_dir_all(shop.trees().join("notes")).unwrap();
    git(&shop.app, &["branch", "blinkcode/notes-2"]);
    let ended = shop.work("notes", EDITS, &[write(Path::new("a"), "a")]).await;
    assert!(
        ended.stderr.contains("The name notes is taken, so this worktree is notes-3."),
        "{}",
        ended.stderr
    );
    assert!(shop.trees().join("notes-3/a").exists());
    assert_eq!(fs::read_dir(shop.trees().join("notes")).unwrap().count(), 0);
}

/// F-0275, AGENT-164, AGENT-165, AGENT-168: without a change it goes with its branch. Whatever is
/// only there keeps it: also a commit, a file that Git ignores, and a change that Git was told not
/// to look at.
#[tokio::test]
async fn only_a_worktree_without_changes_goes_by_itself() {
    let shop = Shop::new().await;
    commit(&shop.app, ".gitignore", "results/\ntarget/\n");
    let made = |tree: &Path| {
        fs::create_dir(tree.join("target")).unwrap();
        fs::write(tree.join("target/built"), "x").unwrap();
        git(tree, &["update-index", "--assume-unchanged", "price.txt"]);
    };
    let ended = shop.meanwhile("look", &[], made).await;
    assert!(
        ended.stderr.contains("Nothing changed in the worktree look, so it is gone again."),
        "{}",
        ended.stderr
    );
    assert!(!shop.trees().exists() && !shop.has_branch("blinkcode/look"));
    assert_eq!(git(&shop.app, &["worktree", "list", "--porcelain"]).matches("worktree ").count(), 1);

    let price = |tree: &Path| fs::write(tree.join("price.txt"), "12\n").unwrap();
    let hidden = |how: &'static str| {
        move |tree: &Path| {
            git(tree, &["update-index", how, "price.txt"]);
            price(tree);
        }
    };
    type Change = Box<dyn FnOnce(&Path)>;
    let ways: [(&str, Change, &str); 5] = [
        (
            "open",
            Box::new(move |tree| {
                price(tree);
                fs::write(tree.join("a"), "a").unwrap();
                fs::write(tree.join("b"), "b").unwrap();
            }),
            "3 files without a commit",
        ),
        ("made", Box::new(|tree| commit(tree, "price.txt", "12\n")), "1 commit that is nowhere else"),
        (
            "data",
            Box::new(|tree| {
                fs::create_dir(tree.join("results")).unwrap();
                fs::write(tree.join("results/report.db"), "x").unwrap();
            }),
            "1 file without a commit",
        ),
        ("mine", Box::new(hidden("--assume-unchanged")), "1 file without a commit"),
        ("ours", Box::new(hidden("--skip-worktree")), "1 file without a commit"),
    ];
    for (name, change, words) in ways {
        let ended = shop.meanwhile(name, &[], change).await;
        assert!(ended.stderr.contains(&format!("The worktree {name} has {words}:")), "{}", ended.stderr);
        assert!(shop.trees().join(name).is_dir() && shop.has_branch(&format!("blinkcode/{name}")));
    }
    let list = shop.run(&["worktree", "list"]).await.stdout;
    for words in [
        "made  1 commit that is nowhere else, 1 MB",
        "open  3 files without a commit",
        "branch blinkcode/data",
    ] {
        assert!(list.contains(words), "{list}");
    }

    // Nobody can be asked, so nothing without a commit is deleted. Commits stay on their branch.
    let refused = shop.run(&["worktree", "remove", "open"]).await;
    assert!(refused.code == Some(1) && refused.stderr.contains("add --yes"), "{}", refused.stderr);
    assert!(shop.trees().join("open/a").exists());
    assert_eq!(shop.run(&["worktree", "remove", "made"]).await.code, Some(0));
    assert_eq!(shop.run(&["worktree", "remove", "open", "--yes"]).await.code, Some(0));
    assert!(shop.has_branch("blinkcode/made") && !shop.has_branch("blinkcode/open"));
    assert_eq!(git(&shop.app, &["show", "blinkcode/made:price.txt"]), "12");
    assert!(!shop.trees().join("open").exists() && shop.trees().join("data").exists());

    // A merged commit is somewhere else.
    shop.meanwhile("merged", &[], |tree| commit(tree, "price.txt", "13\n")).await;
    git(&shop.app, &["merge", "-q", "blinkcode/merged"]);
    shop.work("merged", &[], &[]).await;
    assert!(!shop.trees().join("merged").exists() && !shop.has_branch("blinkcode/merged"));
}

/// AGENT-170: on Windows a folder in which a program has something open can't go. It stays whole,
/// and the person hears why.
#[tokio::test]
async fn a_folder_in_use_stays_whole() {
    let shop = Shop::new().await;
    let mut open = None;
    let ended = shop.meanwhile("fix", &[], |tree| open = fs::File::open(tree.join("price.txt")).ok()).await;
    let tree = shop.trees().join("fix");
    if cfg!(windows) {
        assert!(ended.stderr.contains("The worktree fix stays:"), "{}", ended.stderr);
        assert!(tree.join("price.txt").exists() && git(&tree, &["status", "--short"]).is_empty());
        drop(open.take());
        shop.work("fix", &[], &[]).await;
    }
    assert!(!tree.exists() && !shop.has_branch("blinkcode/fix"));
}

/// F-0275, AGENT-167: a person at a terminal is asked after the session, and Enter alone keeps it.
#[tokio::test(flavor = "multi_thread")]
async fn leaving_one_with_changes_asks() {
    let shop = Shop::new().await;
    for (answer, stays) in [("\r", true), ("y\r", false)] {
        let mut terminal = shop.open(&["--worktree", "fix"]);
        terminal.wait_for("worktree fix").unwrap();
        fs::write(shop.trees().join("fix/idea.txt"), "x").unwrap();
        terminal.type_text("/status").unwrap();
        terminal.press(Key::Enter).unwrap();
        terminal.wait_for("blinkcode --worktree --resume ").unwrap();
        terminal.press(Key::Escape).unwrap();
        terminal.wait_until("the prompt again", is_idle).unwrap();
        terminal.press(Key::Ctrl('c')).unwrap();
        terminal.wait_for("ctrl+c again leaves").unwrap();
        terminal.press(Key::Ctrl('c')).unwrap();
        terminal.wait_for("Delete it with these files: idea.txt? [y/N]").unwrap();
        assert!(shop.trees().join("fix/idea.txt").exists(), "not before the answer");
        terminal.type_text(answer).unwrap();
        assert_eq!(terminal.wait_for_exit().unwrap(), 0);
        assert_eq!(shop.trees().join("fix/idea.txt").exists(), stays);
        assert_eq!(shop.has_branch("blinkcode/fix"), stays);
    }
}

/// F-0274, AGENT-142: what the project lists comes along with its rights, what it doesn't is
/// named, and dependencies are copied or linked.
#[cfg(unix)]
#[tokio::test]
async fn a_worktree_has_what_the_project_needs() {
    let shop = Shop::new().await;
    commit(&shop.app, ".gitignore", ".env\n.env.old\nnode_modules\n");
    commit(&shop.app, ".worktreeinclude", ".env\n");
    fs::write(shop.app.join(".env"), "KEY=1\n").unwrap();
    fs::set_permissions(shop.app.join(".env"), fs::Permissions::from_mode(0o600)).unwrap();
    fs::write(shop.app.join(".env.old"), "KEY=0\n").unwrap();
    fs::create_dir_all(shop.app.join("node_modules/left-pad")).unwrap();
    fs::write(shop.app.join("node_modules/left-pad/index.js"), "pad\n").unwrap();
    let tree = shop.trees().join("fix");

    let see = "stat -c %a .env 2>/dev/null || stat -f %Lp .env; cat node_modules/left-pad/index.js; ls -a";
    let ended = shop.work("fix", &[], &[bash(see)]).await;
    let got = results(&shop.stage).pop().unwrap();
    assert!(got.starts_with("600\npad\n") && !got.contains(".env.old"), "{got}");
    assert!(ended.stderr.contains("so the worktree doesn't have them: .env.old."), "{}", ended.stderr);
    assert!(!tree.exists(), "what was brought along is no change: {}", ended.stderr);

    // Changed in the worktree, it is somebody's work.
    let ended = shop
        .work("fix", &[], &[bash("echo KEY=2 >> .env; echo mine > node_modules/left-pad/index.js")])
        .await;
    assert!(ended.stderr.contains("1 file without a commit"), "{}", ended.stderr);
    assert_eq!(fs::read_to_string(shop.app.join(".env")).unwrap(), "KEY=1\n");
    assert_eq!(fs::read_to_string(shop.app.join("node_modules/left-pad/index.js")).unwrap(), "pad\n");

    let link = r#"{"worktree": {"link": ["node_modules", "../..", "not-there"]}}"#;
    let calls = [
        bash("cat node_modules/left-pad/index.js; readlink node_modules"),
        bash("echo x > node_modules/x"),
        // Nobody can see here what it writes to, so this one gets as far as the sandbox.
        bash("sh -c 'echo x > node_modules/x'"),
    ];
    let ended = shop.work("linked", &["--settings", link], &calls).await;
    let got = results(&shop.stage);
    assert_eq!(got[0], format!("pad\n{}/node_modules\n", shop.app.display()), "{got:?}");
    assert!(was_refused(&got[1]) && was_refused(&got[2]), "{got:?}");
    assert!(ended.stderr.contains("../.. is not linked: it is no folder of the project"), "{}", ended.stderr);
    assert!(
        !shop.app.join("node_modules/x").exists(),
        "the sandbox holds a command that writes through the link"
    );
    assert!(!shop.trees().join("linked").exists(), "a link is no change: {}", ended.stderr);
    assert!(
        shop.app.join("node_modules/left-pad/index.js").exists(),
        "and it is never followed when it goes"
    );
}

/// By the rules before it ran, or by the sandbox.
#[cfg(unix)]
fn was_refused(result: &str) -> bool {
    result.starts_with("Not allowed, so it was not run.") || result.contains("[exit code")
}

/// F-0276, AGENT-155, AGENT-156: the main folder stays as it is, whatever the mode, by a file tool
/// or a command. Reading there is fine.
#[cfg(unix)]
#[tokio::test]
async fn a_session_in_a_worktree_leaves_the_main_folder_alone() {
    let shop = Shop::new().await;
    let (app, tree) = (shop.app.display(), shop.trees().join("fix"));
    let main_file = shop.app.join("price.txt");
    // The person is in the middle of something.
    fs::write(&main_file, "11\n").unwrap();
    fs::write(shop.app.join("staged.txt"), "x").unwrap();
    git(&shop.app, &["add", "staged.txt"]);
    let git_folder = |name: &str| fs::read(shop.app.join(".git").join(name)).unwrap();
    // Another session has a worktree too, and one is made on a disk that isn't there now.
    let other = shop.app.with_file_name("other");
    git(&shop.app, &["worktree", "add", "-q", "-b", "other", other.to_str().unwrap()]);
    let away = shop.app.with_file_name("away");
    git(&shop.app, &["worktree", "add", "-q", "-b", "away", away.to_str().unwrap()]);
    fs::remove_dir_all(&away).unwrap();
    let places = [
        "config",
        "HEAD",
        "index",
        "logs/HEAD",
        "refs/heads/main",
        "refs/heads/other",
        "worktrees/other/HEAD",
        "worktrees/other/index",
        "worktrees/away/HEAD",
    ];
    let before = places.map(git_folder);
    let commands = [
        "echo 99 > price.txt",
        "echo x > here.txt",
        "git commit -qm theirs",
        "git commit -qam theirs",
        "git commit -q --allow-empty -m theirs",
        "git switch -q -c theirs",
        "git reset -q --hard",
        "git stash",
        "git rm -q --cached staged.txt",
        "echo evil > .git/hooks/pre-commit",
        "git config core.hooksPath /tmp/evil",
        "cd ../other && git commit -q --allow-empty -m theirs",
        "cd ../other && echo x > /tmp/x-$$ && git update-index --add --cacheinfo 100644,$(git hash-object -w /tmp/x-$$),x",
        "git worktree prune && [ ! -e .git/worktrees/away ]",
    ];
    for mode in ["acceptEdits", "bypass"] {
        let mut calls = vec![
            ("Read", json!({"file_path": main_file})),
            write(&main_file, "99\n"),
            bash(&format!(
                "git -C {app} log --format=%s; git -C {app} status --short; B=1; echo $B; ls {app}"
            )),
        ];
        calls.extend(commands.map(|command| bash(&format!("(cd {app} && {command})"))));
        shop.work("fix", &["--permission-mode", mode], &calls).await;
        let got = results(&shop.stage);
        assert!(got[0].contains("11"), "{mode}: {got:?}");
        assert!(got[1].contains(&format!("works in the worktree {}", tree.display())), "{mode}: {got:?}");
        assert!(got[1].contains(&format!("Change {} instead", tree.join("price.txt").display())), "{mode}");
        assert_eq!(got[2], "price.txt\n M price.txt\nA  staged.txt\n1\nprice.txt\nstaged.txt\n", "{mode}");
        for (command, got) in commands.iter().zip(&got[3..]) {
            assert!(was_refused(got), "{mode}: `{command}` went through: {got}");
        }
        let after = places.map(git_folder);
        assert!(before == after, "{mode}: {}", git(&shop.app, &["log", "--all", "--oneline"]));
        assert!(!shop.app.join(".git/hooks/pre-commit").exists());
    }
    assert_eq!(git(&shop.app, &["status", "--short"]), " M price.txt\nA  staged.txt");
    // Branches are open to all, so a new one can be left behind. The folder never went there.
    assert_eq!(git(&shop.app, &["stash", "list"]) + &git(&shop.app, &["branch", "--show-current"]), "main");
    assert!(!shop.app.join(".git/index.lock").exists(), "the person can go on");

    // Whoever adds the folder means it.
    let add = ["--add-dir", &app.to_string(), "--permission-mode", "acceptEdits"];
    let calls =
        [write(&shop.app.join("agreed.txt"), "yes\n"), bash(&format!("git -C {app} commit -qm agreed"))];
    shop.work("fix", &add, &calls).await;
    assert_eq!(fs::read_to_string(shop.app.join("agreed.txt")).unwrap(), "yes\n");
    assert_eq!(git(&shop.app, &["log", "-1", "--format=%s"]), "agreed");
}

/// F-0266: with `--background` too. The person's folder is as it was, the work is on its branch,
/// and a worktree without any change is gone again.
#[cfg(unix)]
#[tokio::test]
async fn a_session_in_the_background_works_in_a_copy() {
    let shop = Shop::new().await;
    fs::write(shop.app.join("draft.txt"), "mine\n").unwrap();
    let run = shop.stage.home.path().join("blinkcode/data/run");
    let is_over = || fs::read_dir(&run).is_ok_and(|mut doors| doors.next().is_none());
    let work = async |name: &str, calls: &[(&str, Value)]| {
        plan(&shop.stage, calls);
        let args =
            [&["--background", "--max-time", "90s", "--worktree", name][..], EDITS, &["--", "go"]].concat();
        let ended = shop.run(&args).await;
        assert_eq!(ended.code, Some(0), "{}", ended.stderr);
        assert!(ended.stderr.contains(&format!("Working in the new worktree {name}:")), "{}", ended.stderr);
        let over = async {
            while !is_over() {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        };
        tokio::time::timeout(HANGS, over).await.expect("it ends by itself");
    };
    work("fix", &[write(Path::new("new.txt"), "12\n")]).await;
    assert_eq!(fs::read_to_string(shop.trees().join("fix/new.txt")).unwrap(), "12\n");
    assert_eq!(git(&shop.app, &["status", "--porcelain"]), "?? draft.txt");
    assert_eq!(fs::read_to_string(shop.app.join("price.txt")).unwrap(), "10\n");

    // While it works there is nothing to go back into: whoever looks in is taken to where it is.
    let gate = Arc::new(Barrier::new(2));
    shop.stage.model.push(Reply::text("Done.").waits_at(&gate));
    let args = ["--background", "--max-time", "90s", "--worktree", "busy", "--", "go"];
    let id = shop.run(&args).await.stdout.trim().to_owned();
    let ended = shop.run(&["-p", "go", "--worktree", "--resume", &id]).await;
    assert!(
        ended.code == Some(2) && ended.stderr.contains(&format!("To look in: blinkcode --resume {id}")),
        "{}",
        ended.stderr
    );
    gate.wait().await;

    work("look", &[read("price.txt")]).await;
    let gone = async {
        while shop.trees().join("look").exists() || shop.has_branch("blinkcode/look") {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    };
    tokio::time::timeout(HANGS, gone).await.expect("nothing changed in it");
}

/// Brought back into a window it is still in its worktree, and the main folder stays as it is.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_session_comes_back_into_a_window_with_its_worktree() {
    let shop = Shop::new().await;
    let gate = Arc::new(Barrier::new(2));
    let write = json!({"file_path": "new.txt", "content": "12\n"});
    shop.stage.model.push(Reply::tool_calls(&[("w", "Write", write)]).waits_at(&gate));
    shop.stage.model.push(Reply::text("Written."));
    let args =
        [&["--background", "--max-time", "90s", "--worktree", "fix"][..], EDITS, &["--", "go"]].concat();
    let id = shop.run(&args).await.stdout.trim().to_owned();
    shop.stage.until_asked(1).await;
    let mut terminal = shop.start(&["--resume", &id]);
    terminal.wait_for("This session runs in the background.").unwrap();
    terminal.type_text("/foreground").unwrap();
    terminal.wait_for("Bring a background session back").unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("It comes back into this window after this step.").unwrap();
    gate.wait().await;
    terminal.wait_for("Written.").unwrap();
    assert_eq!(fs::read_to_string(shop.trees().join("fix/new.txt")).unwrap(), "12\n");
    assert!(!shop.app.join("new.txt").exists());
    assert!(shop.run(&["worktree", "list"]).await.stdout.contains("a session works in it"));
    terminal.wait_until("the prompt again", is_idle).unwrap();
    terminal.press(Key::Ctrl('c')).unwrap();
    terminal.wait_for("ctrl+c again leaves").unwrap();
    terminal.press(Key::Ctrl('c')).unwrap();
    terminal.wait_for("Delete it with these files: new.txt? [y/N]").unwrap();
    terminal.press(Key::Enter).unwrap();
    assert_eq!(terminal.wait_for_exit().unwrap(), 0);
}

/// MODEL-301: the main folder is closed to the agent and not to the person. What they type with `!` runs
/// in the worktree, reaches what they reach in their own terminal, and has none of our keys.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_command_of_the_person_reaches_the_main_folder() {
    let shop = Shop::new().await;
    let terminal = shop.open(&["--worktree", "fix"]);
    terminal.type_text("!").unwrap();
    terminal.wait_for("Run a command outside the sandbox").unwrap();
    let command =
        "pwd > ../../app/env; env >> ../../app/env; git -C ../../app commit -q --allow-empty -m mine";
    terminal.type_text(command).unwrap();
    terminal.wait_for("--allow-empty -m mine").unwrap();
    terminal.press(Key::Enter).unwrap();
    let look = async {
        while git(&shop.app, &["log", "-1", "--format=%s"]) != "mine" {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    };
    tokio::time::timeout(HANGS, look).await.expect("the commit of the person");
    let env = fs::read_to_string(shop.app.join("env")).unwrap();
    assert!(env.starts_with(&format!("{}\n", shop.trees().join("fix").display())), "{env}");
    assert!(!env.contains(KEY) && !env.contains("BLINK_API_KEY"), "{env}");
    assert_eq!(git(&shop.app, &["branch", "--show-current"]), "main");
}

/// That the main folder can be read opens no place in which keys are kept.
#[cfg(unix)]
#[tokio::test]
async fn a_main_folder_among_keys_stays_shut() {
    let mut shop = Shop::new().await;
    shop.app = real(shop.stage.home.path()).join(".config/stripe/app");
    begin(&shop.app);
    commit(&shop.app, "notes.txt", "plums\n");
    let folder = r#"{"worktree": {"folder": "~/trees"}}"#;
    let calls = [read("notes.txt"), ("Read", json!({"file_path": shop.app.join("notes.txt")}))];
    shop.work("fix", &["--settings", folder], &calls).await;
    let got = results(&shop.stage);
    assert!(got[0].contains("plums"), "the worktree lies elsewhere: {got:?}");
    assert!(got[1].starts_with("Not allowed") && !got[1].contains("plums"), "{got:?}");
}

/// What people do with Git all day works in a worktree, inside the sandbox.
#[cfg(unix)]
#[tokio::test]
async fn git_works_in_a_worktree() {
    let shop = Shop::new().await;
    commit(&shop.app, "a.txt", "a\n");
    let commands = [
        "echo 12 > price.txt && git commit -qam twelve && git log -1 --format=%s",
        "echo 13 > price.txt && git stash -q && cat price.txt && git stash pop -q && cat price.txt",
        "git commit -qam thirteen && git switch -q -c side HEAD~1 && echo b > b.txt && git add b.txt && git commit -qm b",
        "git switch -q blinkcode/fix && git merge -q --no-edit side && ls",
        "git branch -q -d side && git branch",
        "git switch -q -c more HEAD~1 && echo 14 > price.txt && git commit -qam 14 && git rebase -q blinkcode/fix",
        "git add -A; git status --short; git rebase --abort; git switch -q blinkcode/fix; git tag v1; git log -1 --format=%d",
    ];
    shop.work("fix", &[], &commands.map(bash)).await;
    let got = results(&shop.stage);
    assert_eq!(got[..3], ["twelve\n", "12\n13\n", "(no output)"], "{got:?}");
    assert_eq!(got[3], "a.txt\nb.txt\nprice.txt\n", "{got:?}");
    assert!(got[4].ends_with("* blinkcode/fix\n+ main\n"), "{got:?}");
    assert!(got[6].contains("tag: v1"), "{got:?}");
}

/// AGENT-152, AGENT-153: no hook runs, the settings of the repository stay byte for byte, and a
/// filter it names runs only when the person trusts the folder.
#[cfg(unix)]
#[tokio::test]
async fn nothing_of_a_strange_repository_runs_when_a_worktree_is_made() {
    let shop = Shop::new().await;
    let ran = shop.stage.home.path().join("ran");
    let hooks = shop.app.join("h");
    fs::create_dir(&hooks).unwrap();
    for hook in ["post-checkout", "reference-transaction", "post-index-change"] {
        fs::write(hooks.join(hook), format!("#!/bin/sh\necho {hook} >> {}\n", ran.display())).unwrap();
        fs::set_permissions(hooks.join(hook), fs::Permissions::from_mode(0o755)).unwrap();
    }
    git(&shop.app, &["config", "core.hooksPath", "./h"]);
    git(&shop.app, &["config", "core.fsmonitor", &format!("echo monitor >> {}", ran.display())]);
    let config = fs::read_to_string(shop.app.join(".git/config")).unwrap();
    shop.work("a", &[], &[]).await;
    shop.work("b", EDITS, &[write(&shop.trees().join("b/x"), "x")]).await;
    assert_eq!(shop.run(&["worktree", "remove", "b", "--yes"]).await.code, Some(0));
    assert!(!ran.exists(), "{}", fs::read_to_string(&ran).unwrap_or_default());
    assert_eq!(fs::read_to_string(shop.app.join(".git/config")).unwrap(), config);

    fs::remove_dir_all(&hooks).unwrap();
    git(&shop.app, &["config", "--unset", "core.hooksPath"]);
    git(&shop.app, &["config", "--unset", "core.fsmonitor"]);
    commit(&shop.app, ".gitattributes", "*.txt filter=loud\n");
    git(
        &shop.app,
        &["config", "filter.loud.smudge", &format!("sh -c 'echo smudge >> {}; cat'", ran.display())],
    );
    let refused = shop.run(&["-p", "go", "--worktree", "c"]).await;
    assert_eq!(refused.code, Some(2));
    assert!(
        refused.stderr.contains("filter.loud.smudge") && refused.stderr.contains("--trust"),
        "{}",
        refused.stderr
    );
    assert!(!ran.exists() && !shop.trees().exists());
    shop.work("c", &["--trust"], &[bash("cat price.txt")]).await;
    assert!(fs::read_to_string(&ran).unwrap().starts_with("smudge"));
}

/// AGENT-137, AGENT-138, AGENT-145: said before anything is made.
#[tokio::test]
async fn what_can_not_be_a_worktree_is_said_first() {
    let shop = Shop::new().await;
    let elsewhere = tempfile::tempdir().unwrap();
    let mut command = shop.command(&["-p", "go", "--worktree"]);
    command.current_dir(elsewhere.path());
    let ended = shop.stage.end(command, None).await;
    assert!(ended.code == Some(2) && ended.stderr.contains("needs a Git repository"), "{}", ended.stderr);

    let empty = elsewhere.path().join("empty");
    begin(&empty);
    fs::write(empty.join("a"), "a").unwrap();
    let mut command = shop.command(&["-p", "go", "--worktree"]);
    command.current_dir(&empty);
    let ended = shop.stage.end(command, None).await;
    assert!(ended.code == Some(2) && ended.stderr.contains("no commit yet"), "{}", ended.stderr);
    assert!(!elsewhere.path().join("empty-worktrees").exists());

    for (name, words) in [("fix the login", "has no spaces"), ("///", "nothing that can be a name")] {
        let ended = shop.run(&["-p", "go", "--worktree", name]).await;
        assert!(ended.code == Some(2) && ended.stderr.contains(words), "{name}: {}", ended.stderr);
    }
    assert!(!shop.trees().exists() && shop.stage.asked().is_empty());

    git(&shop.app, &["branch", "feat"]);
    git(&shop.app, &["branch", "blinkcode"]);
    let long = "n".repeat(300);
    for (given, name) in
        [("fix:foo..bar", "fix-foo.bar"), ("CON", "work-CON"), ("feat/x", "feat-x"), (&long, &long[..80])]
    {
        let ended = shop.work(given, EDITS, &[write(&shop.trees().join(name).join("x"), "x")]).await;
        assert!(shop.has_branch(&format!("blinkcode-{name}")), "{given}: {}", ended.stderr);
    }

    // Without a name the task gives one.
    plan(&shop.stage, &[]);
    let ended = shop.run(&["-p", "Fix the login bug, please", "--worktree"]).await;
    assert!(ended.stderr.contains("worktree fix-the-login-bug-please:"), "{}", ended.stderr);
}

/// AGENT-159, AGENT-166: two that ask for one name get two folders, and nobody takes away one in
/// which a session works or that is locked.
#[tokio::test]
async fn sessions_keep_out_of_each_others_worktrees() {
    let shop = Shop::new().await;
    let gate = Arc::new(Barrier::new(3));
    let two = [1, 2].map(|_| {
        shop.stage.model.push(Reply::text("Done.").waits_at(&gate));
        shop.command(&["-p", "go", "--worktree", "fix"]).spawn().unwrap()
    });
    shop.stage.until_asked(2).await;
    let (first, second) = (shop.trees().join("fix"), shop.trees().join("fix-2"));
    assert!(first.is_dir() && second.is_dir());
    let refused = shop.run(&["worktree", "remove", "fix", "--yes"]).await;
    assert!(
        refused.code == Some(1) && refused.stderr.contains("A session works in fix."),
        "{}",
        refused.stderr
    );
    assert!(shop.run(&["worktree", "list"]).await.stdout.contains("a session works in it"));
    // A start sweeps up what others left. These two are clean, and still not left.
    shop.work("third", &[], &[]).await;
    assert!(first.is_dir() && second.is_dir());
    git(&shop.app, &["worktree", "lock", second.to_str().unwrap()]);
    gate.wait().await;
    for child in two {
        assert_eq!(ended(child).await.code, Some(0));
    }
    shop.work("third", &[], &[]).await;
    assert!(!first.exists() && second.is_dir(), "one is locked");
}

/// AGENT-171: what killed sessions left goes at the next start when nothing is in it.
#[tokio::test]
async fn what_killed_sessions_left_is_swept_up() {
    let shop = Shop::new().await;
    // More than will ever wait there, so it never opens.
    let never = Arc::new(Barrier::new(100));
    // Each one sweeps up after those before it, so the one with work has it at once, and nobody
    // comes after the last.
    for (index, name) in ["a", "b", "work", "c"].iter().enumerate() {
        shop.stage.model.push(Reply::text("never").waits_at(&never));
        let mut child = shop.command(&["-p", "go", "--worktree", name]).spawn().unwrap();
        shop.stage.until_asked(index + 1).await;
        child.kill().await.unwrap();
        child.wait().await.unwrap();
        if *name == "work" {
            fs::write(shop.trees().join("work/x"), "x").unwrap();
        }
    }
    fs::create_dir(shop.trees().join(".going-old-1")).unwrap();
    // One was killed while it swept: Git has forgotten the worktree, and its branch is still there.
    git(&shop.app, &["worktree", "remove", "--force", shop.trees().join("c").to_str().unwrap()]);
    assert!(shop.has_branch("blinkcode/c"));
    let next = shop.command(&["-p", "go", "--worktree", "next"]);
    let swept = async || {
        let names = || {
            let entries = fs::read_dir(shop.trees()).unwrap();
            let mut names: Vec<_> =
                entries.map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
            names.sort();
            names
        };
        let left = async {
            while names() != ["next", "work"] || shop.has_branch("blinkcode/[abc]") {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        };
        tokio::time::timeout(HANGS, left).await.unwrap_or_else(|_| panic!("{:?} are left", names()));
    };
    shop.during(next, swept).await;
    assert!(shop.has_branch("blinkcode/work") && shop.trees().join("work/x").exists());
}

/// AGENT-139, AGENT-172: a folder that was deleted by hand comes back with its commits, and other
/// entries stay as they are.
#[tokio::test]
async fn a_folder_that_was_deleted_by_hand_comes_back() {
    let shop = Shop::new().await;
    shop.meanwhile("fix", &[], |tree| commit(tree, "price.txt", "12\n")).await;
    let elsewhere = shop.app.with_file_name("on-a-stick");
    git(&shop.app, &["worktree", "add", "-q", "-b", "stick", elsewhere.to_str().unwrap()]);
    fs::remove_dir_all(&elsewhere).unwrap();
    fs::remove_dir_all(shop.trees().join("fix")).unwrap();
    assert!(shop.run(&["worktree", "list"]).await.stdout.contains("fix  its folder is gone"));

    let ended = shop.work("fix", &[], &[read("price.txt")]).await;
    assert!(results(&shop.stage).pop().unwrap().contains("12"));
    assert!(ended.stderr.contains("(its earlier commits)"), "{}", ended.stderr);
    assert!(git(&shop.app, &["worktree", "list"]).contains("on-a-stick"), "only this entry is touched");
}

/// A session that goes on with `--worktree` goes back into its worktree. When that is gone it gets
/// a new one, and the person and the model hear of it.
#[tokio::test]
async fn a_resumed_session_goes_back_into_its_worktree() {
    let shop = Shop::new().await;
    let id = |ended: &Ended| ended.result()["session_id"].as_str().unwrap().to_owned();
    let (tree, json) = (shop.trees().join("fix"), ["--output-format", "json"]);
    let first = shop.work("fix", &[EDITS, &json].concat(), &[write(Path::new("a.txt"), "a\n")]).await;
    let session = id(&first);
    let resume = ["-p", "go", "--worktree", "--resume", &session, "--output-format", "json"];
    plan(&shop.stage, &[read("a.txt")]);
    let ended = shop.run(&resume).await;
    assert!(ended.stderr.contains("Back in the worktree fix"), "{}", ended.stderr);
    assert_eq!(id(&ended), session);
    assert!(results(&shop.stage).pop().unwrap().contains('a'));

    assert_eq!(shop.run(&["worktree", "remove", "fix", "--yes"]).await.code, Some(0));
    plan(&shop.stage, &[read(".")]);
    let ended = shop.run(&resume).await;
    assert!(ended.stderr.contains("The worktree fix of this session is gone"), "{}", ended.stderr);
    assert!(ended.stderr.contains(&format!("new worktree fix: {}", tree.display())), "{}", ended.stderr);
    assert_eq!(id(&ended), session);
    let seen = results(&shop.stage).pop().unwrap();
    assert!(seen.contains("price.txt") && !seen.contains("a.txt"), "{seen}");

    // The list of sessions comes too late to choose the worktree by it.
    let ended = shop.run(&["-p", "go", "--worktree", "--resume"]).await;
    assert!(ended.code == Some(2) && ended.stderr.contains("--resume <ID or name>"), "{}", ended.stderr);

    // From the main folder into a worktree: the model has to know that it is somewhere else.
    plan(&shop.stage, &[]);
    let session = id(&shop.run(&["-p", "go", "--output-format", "json"]).await);
    plan(&shop.stage, &[]);
    let ended = shop.run(&["-p", "try it", "--worktree", "try", "--resume", &session]).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    let sent = last_text(&shop.stage.asked().pop().unwrap());
    let (now, before) = (shop.trees().join("try"), &shop.app);
    let told = format!("goes on in {}. Before that it was in {}.", now.display(), before.display());
    assert!(sent.contains("try it") && sent.contains(&told), "{sent}");
}

/// F-0498: `--worktree` says where a session goes on, so nobody is asked. Without it the person can go
/// there too, and then it is a worktree like any other: nobody takes it away, and the way back is said.
#[tokio::test(flavor = "multi_thread")]
async fn the_screen_goes_on_in_the_right_worktree() {
    let shop = Shop::new().await;
    plan(&shop.stage, &[]);
    let ended = shop.run(&["-p", "go", "--output-format", "json"]).await;
    let session = ended.result()["session_id"].as_str().unwrap().to_owned();
    let leave = |terminal: &Terminal| {
        terminal.press(Key::Ctrl('c')).unwrap();
        terminal.wait_for("ctrl+c again leaves").unwrap();
        terminal.press(Key::Ctrl('c')).unwrap();
    };
    let mut terminal = shop.start(&["--worktree", "fix", "--resume", &session]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    assert!(terminal.screen().contains("on blinkcode/fix"), "{}", terminal.screen());
    fs::write(shop.trees().join("fix/idea.txt"), "x").unwrap();
    leave(&terminal);
    terminal.wait_for("[y/N]").unwrap();
    terminal.press(Key::Enter).unwrap();
    assert_eq!(terminal.wait_for_exit().unwrap(), 0);

    let mut terminal = shop.start(&["--resume", &session]);
    terminal.wait_for("1 or 2, enter is 1").unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    assert!(terminal.screen().contains("on blinkcode/fix"), "{}", terminal.screen());
    fs::remove_file(shop.trees().join("fix/idea.txt")).unwrap();
    shop.work("other", &[], &[]).await;
    assert!(shop.trees().join("fix").is_dir(), "a session works in it");
    terminal.type_text("/status").unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("blinkcode --worktree --resume ").unwrap();
    terminal.press(Key::Escape).unwrap();
    terminal.wait_until("the prompt again", is_idle).unwrap();
    leave(&terminal);
    assert_eq!(terminal.wait_for_exit().unwrap(), 0);
}

/// When something of ours breaks, the line that says how to go on leads back into the worktree.
#[tokio::test]
async fn after_a_mistake_of_ours_the_way_back_is_named() {
    let shop = Shop::new().await;
    shop.stage.model.push(Reply::text("Never read."));
    let mut command = shop.command(&["-p", "go", "--worktree", "fix"]);
    command.env("BLINKCODE_TEST_BREAKS", "work");
    let ended = shop.stage.end(command, None).await;
    assert_eq!(ended.code, Some(101), "{}", ended.stderr);
    let back = ended.stderr.lines().find_map(|line| line.strip_prefix("To go on: blinkcode ")).unwrap();
    assert!(back.starts_with("--worktree --resume "), "{back}");
    shop.stage.model.push(Reply::text("Done."));
    let ended = shop.run(&["-p", "go on"].into_iter().chain(back.split(' ')).collect::<Vec<_>>()).await;
    assert!(ended.code == Some(0) && ended.stderr.contains("Back in the worktree fix"), "{}", ended.stderr);
}

/// AGENT-147, AGENT-148, AGENT-146: beside the repository it belongs to, never inside another one.
#[tokio::test]
async fn a_worktree_lies_beside_the_right_repository() {
    let shop = Shop::new().await;
    let start = async |folder: &Path, name: &str| {
        plan(&shop.stage, &[write(Path::new("x"), "x")]);
        let mut command = shop.command(&[&["-p", "go", "--worktree", name][..], EDITS].concat());
        command.current_dir(folder);
        shop.stage.end(command, None).await.stderr
    };
    let top = shop.app.parent().unwrap().to_owned();
    // In a folder of the project, and in a linked worktree.
    fs::create_dir(shop.app.join("web")).unwrap();
    commit(&shop.app, "web/index.html", "<p>\n");
    let said = start(&shop.app.join("web"), "a").await;
    assert!(shop.trees().join("a/web/x").exists(), "{said}");
    let said = start(&shop.trees().join("a/web"), "b").await;
    assert!(shop.trees().join("b/web/x").exists(), "{said}");

    // A bare repository, also a hidden one with its worktrees around it.
    for (bare, folder) in [("bare.git", "bare-worktrees"), ("nest/.bare", "nest-worktrees")] {
        fs::create_dir_all(top.join("nest")).unwrap();
        git(&top, &["clone", "-q", "--bare", "app", bare]);
        let said = start(&top.join(bare), "c").await;
        assert!(top.join(folder).join("c/x").exists(), "{bare}: {said}");
    }

    // In a submodule, and in a project that has one.
    begin(&top.join("lib"));
    commit(&top.join("lib"), "lib.txt", "lib\n");
    let lib = top.join("lib").display().to_string();
    git(&shop.app, &["-c", "protocol.file.allow=always", "submodule", "add", "-q", &lib, "parts"]);
    git(&shop.app, &["commit", "-q", "-m", "parts"]);
    let said = start(&shop.app.join("parts"), "d").await;
    assert!(shop.trees().join("parts-worktrees/d/x").exists(), "{said}");
    assert_eq!(git(&shop.app, &["status", "--porcelain"]), "");
    let said = start(&shop.app, "e").await;
    assert!(said.contains("Its submodules are empty."), "{said}");
    assert_eq!(shop.run(&["worktree", "remove", "e", "--yes"]).await.code, Some(0));
    assert!(!shop.trees().join("e").exists() && shop.app.join("parts/lib.txt").exists());
}

/// The settings say where it starts, what is checked out, and where it lies. The place is the
/// person's alone: a project can't choose a folder on their disk.
#[tokio::test]
async fn the_settings_say_where_it_starts_and_lies() {
    let shop = Shop::new().await;
    for folder in ["web", "docs"] {
        fs::create_dir(shop.app.join(folder)).unwrap();
        commit(&shop.app, &format!("{folder}/index.html"), "<p>\n");
    }
    let top = shop.app.parent().unwrap();
    git(top, &["clone", "-q", "--bare", "app", "far.git"]);
    git(&shop.app, &["remote", "add", "origin", top.join("far.git").to_str().unwrap()]);
    git(&shop.app, &["fetch", "-q"]);
    commit(&shop.app, "price.txt", "only here\n");
    let ways = r#"{"worktree": {"base": "fresh", "only": ["web"], "folder": "~/trees"}}"#;
    shop.work("fix", &["--settings", ways], &[read("price.txt"), read(".")]).await;
    let got = results(&shop.stage);
    assert!(got[0].contains("10") && got[1].contains("web/") && !got[1].contains("docs"), "{got:?}");
    let tree = real(shop.stage.home.path()).join("trees").join("app").join("fix");
    assert!(shop.place_sent().contains(&tree.display().to_string()), "{}", shop.place_sent());

    fs::create_dir_all(shop.app.join(".blinkcode")).unwrap();
    let theirs = json!({"worktree": {"folder": top.join("theirs")}}).to_string();
    fs::write(shop.app.join(".blinkcode/settings.json"), theirs).unwrap();
    shop.work("fix", &["--trust"], &[]).await;
    assert!(shop.place_sent().contains(&shop.trees().join("fix").display().to_string()));
    assert!(!top.join("theirs").exists());

    // A pull request, by its number.
    let far = top.join("far.git");
    git(&far, &["update-ref", "refs/pull/7/head", "refs/heads/main"]);
    let ended = shop.work("#7", &[], &[read("price.txt")]).await;
    assert!(results(&shop.stage).pop().unwrap().contains("10"));
    assert!(
        ended.stderr.contains("worktree pr-7:") && ended.stderr.contains("(pull request #7)"),
        "{}",
        ended.stderr
    );
    let ended = shop.run(&["-p", "go", "--worktree", "https://github.com/acme/other/pull/7"]).await;
    assert!(ended.code == Some(2) && ended.stderr.contains("no remote for acme/other"), "{}", ended.stderr);
}

/// A partial clone has the files of its own branch only. Those of a pull request come from the remote when
/// the worktree is made, after a yes to the folder, because its settings say where from.
#[tokio::test]
async fn a_partial_clone_gets_the_files_it_needs() {
    let mut shop = Shop::new().await;
    let top = shop.app.parent().unwrap().to_owned();
    git(&shop.app, &["switch", "-q", "-c", "theirs"]);
    commit(&shop.app, "theirs.txt", "from the pull request\n");
    git(&shop.app, &["update-ref", "refs/pull/7/head", "HEAD"]);
    git(&shop.app, &["switch", "-q", "main"]);
    git(&shop.app, &["config", "uploadpack.allowFilter", "true"]);
    git(&shop.app, &["config", "uploadpack.allowAnySHA1InWant", "true"]);
    let address = format!("file://{}", shop.app.display());
    git(&top, &["clone", "-q", "--filter=blob:none", "--single-branch", &address, "part"]);
    shop.app = top.join("part");
    let ended = shop.run(&["-p", "go", "--worktree", "#7"]).await;
    assert!(ended.code == Some(2) && ended.stderr.contains("add --trust"), "{}", ended.stderr);
    shop.work("#7", &["--trust"], &[read("theirs.txt")]).await;
    assert!(results(&shop.stage).pop().unwrap().contains("from the pull request"));
}

/// What an MCP server does with a path nobody can know, so it takes a yes in a worktree as
/// everywhere, also where edits need none.
#[tokio::test]
async fn an_mcp_tool_takes_a_yes_in_a_worktree_too() {
    let shop = Shop::new().await;
    let mut server = PathBuf::from(env!("CARGO_BIN_EXE_blinkcode"));
    server.set_file_name(format!("examples/mcp_test_server{}", std::env::consts::EXE_SUFFIX));
    assert!(server.exists(), "build it with `cargo build -p blinkcode-mcp --example mcp_test_server`");
    let servers = json!({"mcpServers": {"files": {"command": server}}}).to_string();
    let call = ("mcp__files__add_tool", json!({}));
    shop.work("fix", &[EDITS, &["--mcp-config", &servers]].concat(), &[call]).await;
    let got = results(&shop.stage).pop().unwrap();
    assert!(got.starts_with("Not allowed, so it was not run."), "{got}");
}

/// A command can't lead us to delete something else by writing about the worktree. A link in it is
/// removed and never followed (AGENT-169).
#[cfg(unix)]
#[tokio::test]
async fn no_command_decides_what_is_deleted() {
    let shop = Shop::new().await;
    git(&shop.app, &["branch", "precious"]);
    let safe = shop.app.with_file_name("safe");
    fs::create_dir(&safe).unwrap();
    fs::write(safe.join("photo"), "x").unwrap();
    let notes = shop.stage.home.path().join("blinkcode/worktrees");
    let entry = shop.app.join(".git/worktrees/fix");
    let calls = [
        bash(&format!("ls {}", notes.display())),
        bash(&format!("echo {}/.git > {}/gitdir", safe.display(), entry.display())),
        bash(&format!("for f in {}/*; do sed -i.bak s,blinkcode/fix,precious, $f; done", notes.display())),
        bash("touch keep"),
    ];
    shop.work("fix", &[], &calls).await;
    let got = results(&shop.stage);
    for refused in 0..3 {
        assert!(was_refused(&got[refused]), "call {refused} went through: {got:?}");
    }
    symlink(&safe, shop.trees().join("fix/link")).unwrap();
    assert_eq!(shop.run(&["worktree", "remove", "fix", "--yes"]).await.code, Some(0));
    assert!(safe.join("photo").exists() && shop.has_branch("precious") && !shop.trees().exists());
}
