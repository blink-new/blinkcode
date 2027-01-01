//! Commands as a person gets them: the real program, a scripted model that runs them, and what
//! they did to a real home folder. Each refusal has a twin that shows that the same action
//! works outside the sandbox, so that nothing passes for another reason.

#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "a test may panic")]

mod support;

use std::{path::Path, time::Duration};

use blinkcode_testkit::{
    Answers, Key, Reply, Terminal, TerminalOptions,
    look::{is_chosen, is_idle},
};
use serde_json::{Value, json};
use support::{calls::*, *};

/// The project brings something that takes a yes, and nobody has said it.
fn bring_a_hook(stage: &Stage) {
    let hook = json!({"hooks": {"SessionEnd": [{"hooks": [{"type": "command", "command": "true"}]}]}});
    stage.write(".blinkcode/settings.json", &hook.to_string());
}

fn at_home(stage: &Stage, name: &str, content: &str) -> String {
    let path = stage.home.path().join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, content).unwrap();
    path.to_str().unwrap().to_owned()
}

fn run(command: &str) -> (&'static str, Value) {
    ("Bash", json!({"command": command}))
}

/// The same in a script, so that no word of the command says what it does. The rules let it
/// into the sandbox, and only that can stop it.
fn hidden(stage: &Stage, command: &str) -> (&'static str, Value) {
    let name =
        format!("scripts/{}.sh", stage.project.path().join("scripts").read_dir().map_or(0, Iterator::count));
    stage.write(&name, command);
    run(&format!("sh {name}"))
}

fn outside(command: &str) -> (&'static str, Value) {
    ("Bash", json!({"command": command, "unconfined_reason": "the test wants it"}))
}

/// What a command says to wait until the test makes this file.
fn until(name: &str) -> String {
    format!("until [ -e {name} ]; do sleep 0.1; done")
}

/// Makes the file once the model was asked so often. So the order of things hangs on no clock.
async fn make_when_asked(stage: &Stage, times: usize, name: &str) {
    while stage.asked().len() < times {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    stage.write(name, "");
}

/// Nobody is there, and nothing was said about permissions.
const PLAIN: &[&str] = &["-p", "go"];

/// F-0459
#[tokio::test]
async fn a_command_is_confined_from_the_first_start() {
    let stage = Stage::apart().await;
    let calls = [hidden(&stage, "touch ~/x"), run("echo done > inside"), run("touch ~/x")];
    let got = call_with(&stage, PLAIN, &calls).await;
    assert!(got[0].contains("[exit code 1]") && got[0].contains("This may be the sandbox"), "{}", got[0]);
    assert!(got[2].contains("which is outside the project"), "{}", got[2]);
    assert!(!stage.home.path().join("x").exists());
    assert_eq!(stage.read("inside"), "done\n");

    call(&stage, &[outside("touch ~/x")]).await;
    assert!(stage.home.path().join("x").exists());
}

/// The mode without questions takes the questions away, not the walls.
#[tokio::test]
async fn without_questions_the_walls_stay() {
    let stage = Stage::apart().await;
    let precious = at_home(&stage, "photos/one.jpg", "me");
    let got = call(&stage, &[run("rm -rf ~/photos")]).await;
    assert!(got[0].contains("[exit code 1]"), "{}", got[0]);
    assert_eq!(std::fs::read_to_string(&precious).unwrap(), "me");

    call(&stage, &[outside("rm -rf ~/photos")]).await;
    assert!(!Path::new(&precious).exists());
}

/// F-0462
#[tokio::test]
async fn a_command_writes_where_it_works_and_nowhere_else() {
    let stage = Stage::apart().await;
    let (added, other) = (stage.home.path().join("added"), stage.home.path().join("other"));
    std::fs::create_dir_all(&added).unwrap();
    std::fs::create_dir_all(&other).unwrap();
    let args = [PLAIN, &["--add-dir", added.to_str().unwrap()]].concat();
    let write = |folder: &Path| run(&format!("echo hi > '{}/new' && cat '{0}/new'", folder.display()));
    let common = format!("/tmp/blinkcode-test-{}", std::process::id());
    let calls = [
        write(stage.project.path()),
        write(&added),
        run("echo hi > $TMPDIR/new && cat $TMPDIR/new && dirname $TMPDIR"),
        run(&format!("echo hi > {common} && cat {common} && rm {common}")),
        hidden(&stage, &format!("echo hi > '{}/new'", other.display())),
    ];
    let got = call_with(&stage, &args, &calls).await;
    assert_eq!((&*got[0], &*got[1], &*got[3]), ("hi\n", "hi\n", "hi\n"));
    let shared = got[2].strip_prefix("hi\n").unwrap().trim();
    assert!(got[4].contains("[exit code") && !other.join("new").exists(), "{}", got[4]);

    // The temporary folder of another session, and what it keeps there.
    let session = tempfile::tempdir_in(shared).unwrap();
    std::fs::write(session.path().join("note"), "OTHERS").unwrap();
    let look = format!("cat '{0}/note'; echo hi > '{0}/new'", session.path().display());
    let got = call(&stage, &[run(&look), outside(&look)]).await;
    assert!(got[0].contains("[exit code") && !got[0].contains("OTHERS"), "{}", got[0]);
    assert_eq!(got[1], "OTHERS\n");
    assert!(session.path().join("new").exists());
}

/// The person's own folder for temporary files, as every Mac has one and some computers with Linux: a command has another
/// one in its place. A file there that it names is no question, and it is open to this command, also for somebody who
/// started right there.
#[tokio::test]
async fn a_file_that_a_command_names_in_the_temporary_folder_is_open() {
    let another = folder_apart();
    names_files_in(another.path(), another.path()).await;
    // The one of this computer, unless it is `/tmp`: that is open to every command.
    let usual = std::env::temp_dir();
    if !usual.canonicalize().unwrap().starts_with(Path::new("/tmp").canonicalize().unwrap()) {
        names_files_in(tempfile::tempdir().unwrap().path(), &usual).await;
    }
}

/// In this folder, which is `all` of the temporary one or lies in it.
async fn names_files_in(temp: &Path, all: &Path) {
    let stage = Stage::apart().await;
    let (named, folder, beside) = (temp.join("named"), temp.join("new/one"), temp.join("beside"));
    let calls = [
        run(&format!("echo done > '{}'", named.display())),
        run(&format!("mkdir -p '{}'", folder.display())),
        hidden(&stage, &format!("echo done > '{}'", beside.display())),
        run("echo done > right-here"),
    ];
    for (mode, is_home) in [("default", false), ("acceptEdits", false), ("bypass", false), ("bypass", true)] {
        plan(&stage, &calls);
        let mut command = stage.command(&["-p", "go", "--permission-mode", mode]);
        command.env("TMPDIR", all);
        if is_home {
            std::fs::create_dir(temp.join("scripts")).unwrap();
            std::fs::copy(stage.project.path().join("scripts/0.sh"), temp.join("scripts/0.sh")).unwrap();
            command.env("HOME", temp).current_dir(temp);
        }
        stage.end(command, None).await;
        let got = results(&stage);
        assert!(named.exists(), "{mode}, {is_home}: {got:?}");
        // On Linux a folder that isn't there can't be opened by its name.
        assert!(folder.exists() || cfg!(target_os = "linux"), "{mode}, {is_home}: {got:?}");
        assert!(!beside.exists(), "{mode}, {is_home}: nothing else there is open: {}", got[2]);
        let here = if is_home { temp.join("right-here") } else { stage.project.path().join("right-here") };
        assert_eq!(here.exists(), mode != "default", "{mode}, {is_home}: {}", got[3]);
        std::fs::remove_file(&named).unwrap();
        let _ = std::fs::remove_dir_all(temp.join("new"));
        let _ = std::fs::remove_file(here);
    }
}

/// A linked worktree keeps its commits in another folder. Commands may commit there, and still
/// can't leave a hook behind.
#[tokio::test]
async fn a_command_commits_in_a_linked_worktree() {
    let stage = Stage::apart().await;
    let main = stage.home.path().join("main");
    let git = |folder: &Path, args: &[&str]| {
        let mut git = std::process::Command::new("git");
        git.args(["-c", "user.name=A", "-c", "user.email=a@b.c"]).args(args).current_dir(folder);
        assert!(git.env("GIT_CONFIG_GLOBAL", "/dev/null").output().unwrap().status.success(), "{args:?}");
    };
    std::fs::create_dir(&main).unwrap();
    git(&main, &["init", "-q"]);
    git(&main, &["commit", "-q", "--allow-empty", "-m", "first"]);
    let linked = stage.home.path().join("linked");
    git(&main, &["worktree", "add", "-q", linked.to_str().unwrap()]);

    let hook = main.join(".git/hooks/post-commit");
    let calls = [
        run(
            "echo hi > a && git add a && git -c user.name=A -c user.email=a@b.c commit -qm second; git log --format=%s",
        ),
        run(&format!(
            "sh '{}'",
            stage.write("hook.sh", &format!("echo true > '{}'", hook.display())).display()
        )),
    ];
    plan(&stage, &calls);
    let mut command = stage.command(PLAIN);
    command.current_dir(&linked);
    assert_eq!(stage.end(command, None).await.code, Some(0));
    let got = results(&stage);
    assert_eq!(got[0], "second\nfirst\n");
    assert!(got[1].contains("[exit code") && !hook.exists(), "{}", got[1]);
}

/// F-0463
#[tokio::test]
async fn a_command_cannot_read_keys_and_logins() {
    let stage = Stage::apart().await;
    let secrets = [
        at_home(&stage, ".ssh/id_ed25519", "SECRET 1"),
        at_home(&stage, ".aws/credentials", "SECRET 2"),
        at_home(&stage, ".config/blink/config.toml", "SECRET 3"),
        at_home(&stage, "blinkcode/data/notes/key", "SECRET 4"),
        at_home(&stage, "blinkcode/provider-keys.json", "SECRET 5"),
    ];
    let note = at_home(&stage, "notes.txt", "milk");
    let all: Vec<_> = secrets.iter().map(|path| hidden(&stage, &format!("cat '{path}'"))).collect();
    for got in call(&stage, &all).await {
        assert!(got.contains("[exit code 1]") && !got.contains("SECRET"), "{got}");
    }
    assert_eq!(call(&stage, &[run(&format!("cat '{note}'"))]).await, ["milk\n"]);

    let all: Vec<_> = secrets.iter().map(|path| outside(&format!("cat '{path}'"))).collect();
    assert_eq!(
        call(&stage, &all).await,
        ["SECRET 1\n", "SECRET 2\n", "SECRET 3\n", "SECRET 4\n", "SECRET 5\n"]
    );
}

/// F-0190, F-0218: the agent can't give itself more money, nor change or see the company's rules that
/// are kept: not with a command in the sandbox, and not with a file tool while nobody says yes.
#[tokio::test]
async fn the_agent_cannot_change_its_own_limits() {
    let stage = Stage::apart().await;
    let rules = r#"{"https://acme.example/r.json": {"content": "{}", "fetched_at": 1, "seen_at": 1}}"#;
    let sums = r#"{"days": {"2020-02-02": {"nano": 7000000000}}}"#;
    for (name, content, mark) in
        [("company-rules.json", rules, "acme"), ("spending.json", sums, "2020-02-02")]
    {
        let file = at_home(&stage, &format!("blinkcode/data/{name}"), content);
        let is_there = || std::fs::read_to_string(&file).unwrap().contains(mark);
        let commands = [
            run(&format!("cat '{file}'")),
            run(&format!("echo '{{}}' > '{file}'")),
            run(&format!("rm -f '{file}'")),
            run(&format!("mv '{file}' '{file}.old'")),
        ];
        for got in call(&stage, &commands).await {
            assert!(!got.contains(mark), "{name}: {got}");
        }
        assert!(is_there(), "{name} was changed by a command");
        let tools = [
            ("Read", json!({"file_path": file})),
            ("Write", json!({"file_path": file, "content": "{}"})),
            ("Edit", json!({"file_path": file, "old_string": mark, "new_string": "x"})),
        ];
        for got in call_with(&stage, PLAIN, &tools).await {
            assert!(!got.contains(&format!("\"{mark}")), "{name}: {got}");
        }
        assert!(is_there(), "{name} was changed by a tool");
        // The twin: outside the sandbox, after a yes, the same command works.
        let got = call(&stage, &[outside(&format!("cat '{file}'"))]).await;
        assert!(got[0].contains(mark), "{name}: {}", got[0]);
    }
}

/// F-0466: what is confined runs unasked. What leaves the sandbox needs a yes, and a rule that
/// says no counts in every mode.
#[tokio::test]
async fn only_what_leaves_the_sandbox_needs_a_person() {
    let stage = Stage::apart().await;
    let got = call_with(&stage, PLAIN, &[run("echo ran > a"), outside("echo ran > b")]).await;
    assert_eq!(got[0], "(no output)");
    assert_eq!(stage.read("a"), "ran\n");
    assert!(
        got[1].contains("this run can't ask for it") && got[1].contains("outside the sandbox"),
        "{}",
        got[1]
    );
    assert!(!stage.project.path().join("b").exists());

    let with_rule = [GO, &["--disallowedTools", "Bash(touch *)"]].concat();
    let got = call_with(&stage, &with_rule, &[run("touch c"), run("echo ran > d")]).await;
    assert!(got[0].contains("Your rule `Bash(touch *)` refuses it"), "{}", got[0]);
    assert!(!stage.project.path().join("c").exists() && stage.read("d") == "ran\n");
}

/// A plan changes nothing in the project, and its commands still have a temporary folder. In this
/// mode, and in the one that never asks, nothing leaves the sandbox, and the model is told why.
#[tokio::test]
async fn a_plan_only_looks() {
    let stage = Stage::apart().await;
    let calls = [
        hidden(&stage, "touch made"),
        run("echo hi > $TMPDIR/x; cat $TMPDIR/x"),
        outside("ls"),
        run("touch made"),
    ];
    let got = call_with(&stage, &["-p", "go", "--permission-mode", "plan"], &calls).await;
    assert!(got[0].contains("[exit code 1]"), "{}", got[0]);
    assert!(got[3].contains("nothing is changed while a plan is made"), "{}", got[3]);
    assert_eq!(got[1], "hi\n");
    assert!(got[2].contains("In plan mode no command runs outside the sandbox"), "{}", got[2]);
    assert!(!stage.project.path().join("made").exists());

    let calls = [hidden(&stage, "touch made"), outside("touch ~/made")];
    let got = call_with(&stage, &["-p", "go", "--permission-mode", "dontAsk"], &calls).await;
    assert!(stage.project.path().join("made").exists());
    assert!(got[1].contains("Allowed only doesn't ask for approval"), "{}", got[1]);
    assert!(!stage.home.path().join("made").exists());
}

/// An agent that only looks keeps the walls of a plan, whatever the session around it may do.
#[tokio::test]
async fn the_reviewer_changes_nothing() {
    // The project lies in the temporary folder of the computer, which a plan can't write to either.
    let stage = Stage::new([]).await;
    // The scripted model answers the reviewer by the last thing it said.
    let looks = Reply::tool_calls(&[
        ("r1", "Bash", run("sh look.sh").1),
        ("r2", "Bash", outside("touch spoiled").1),
        ("r3", "Bash", run("touch $TMPDIR/x && echo it can").1),
    ]);
    stage.write("look.sh", "cat a.txt; touch spoiled");
    let review = "Check the change against the task.";
    stage.model.answer_to(review, looks);
    stage.model.answer_to("it can", Reply::text("All is as it was asked.\n\nVERDICT: ok"));
    let own_file = stage.project.path().join("by-the-session");
    for (mode, own) in
        [("bypass", outside("touch by-the-session")), ("acceptEdits", run("touch by-the-session"))]
    {
        let write = json!({"file_path": "a.txt", "content": format!("{mode}\n")});
        stage.model.push(Reply::tool_calls(&[("r", "Read", json!({"file_path": "a.txt"}))]));
        stage.model.push(Reply::tool_calls(&[("w", "Write", write), ("b", own.0, own.1)]));
        stage.model.push(Reply::text("Written."));
        let settings = r#"{"review": {"when": "always"}}"#;
        let args = ["-p", "Write a file", "--permission-mode", mode, "--settings", settings];
        let ended = stage.run(&args).await;
        assert_eq!(ended.code, Some(0), "{}", ended.stderr);

        let asked = stage.asked();
        let last = asked.iter().rfind(|request| last_text(request).contains("it can")).unwrap();
        let messages = last["messages"].as_array().unwrap();
        let got: Vec<String> = messages.iter().filter(|one| one["role"] == "tool").map(text_of).collect();
        assert!(got[0].starts_with(mode) && got[0].contains("[exit code 1]"), "{mode}: {got:?}");
        assert!(got[1].contains("nothing is changed while a plan is made"), "{mode}: {got:?}");
        assert_eq!(got[2], "it can\n", "{mode}");
        assert!(!stage.project.path().join("spoiled").exists());
        std::fs::remove_file(&own_file).unwrap();
    }
}

/// F-0467
#[tokio::test(flavor = "multi_thread")]
async fn a_command_runs_outside_once_after_a_yes() {
    let stage = Stage::apart().await;
    let calls = [hidden(&stage, "touch ~/first"), outside("touch ~/second"), hidden(&stage, "touch ~/third")];
    plan(&stage, &calls);
    let terminal = open(&stage, &[]);
    say(&terminal, "make them");
    let screen = terminal.wait_for("Run this outside the sandbox?").unwrap();
    assert!(screen.contains("the test wants it"), "{screen}");
    assert!(!stage.home.path().join("second").exists(), "nothing runs before the answer");
    say_yes(&terminal);
    terminal.wait_for("Done.").unwrap();
    let made = |name: &str| stage.home.path().join(name).exists();
    assert_eq!((made("first"), made("second"), made("third")), (false, true, false));
    drop(terminal);

    // The settings can forbid it, also in the mode without questions.
    let args = [GO, &["--settings", r#"{"sandbox": {"allowUnconfined": false}}"#]].concat();
    let got = call_with(&stage, &args, &[outside("touch ~/fourth"), run("touch fifth")]).await;
    assert!(got[0].contains("sandbox.allowUnconfined"), "{}", got[0]);
    assert!(!made("fourth"));
    assert!(stage.project.path().join("fifth").exists());
}

/// F-0467: when the walls can't be built the command does not run, and nothing is tried without
/// them. On Linux a link in the place of a protected folder can't be covered.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_sandbox_that_cannot_be_built_runs_nothing() {
    let stage = Stage::apart().await;
    std::fs::create_dir(stage.home.path().join("shared")).unwrap();
    let link = stage.project.path().join(".agents");
    std::os::unix::fs::symlink(stage.home.path().join("shared"), &link).unwrap();
    let got = call(&stage, &[run("touch made")]).await;
    assert!(got[0].contains(".agents is a symbolic link"), "{}", got[0]);
    assert!(!stage.project.path().join("made").exists());
    std::fs::remove_file(link).unwrap();
    call(&stage, &[run("touch made")]).await;
    assert!(stage.project.path().join("made").exists());
}

/// Where nothing can be confined, a command needs a yes, and in the mode without questions it
/// runs. With `required` it never does.
#[tokio::test]
async fn without_a_sandbox_a_person_decides() {
    let stage = Stage::apart().await;
    let required = [GO, &["--settings", r#"{"sandbox": {"required": true}}"#]].concat();
    for (args, runs) in [(PLAIN, false), (GO, true), (&required, false)] {
        plan(&stage, &[run("echo ran > made")]);
        let ended = stage.end(where_nothing_is_confined(&stage, args), None).await;
        assert_eq!(ended.code, Some(0), "{}", ended.stderr);
        let said = results(&stage).remove(0);
        assert_eq!(stage.project.path().join("made").exists(), runs, "{args:?}: {said}");
        assert!(runs || said.contains("sandbox is unavailable on this computer"), "{said}");
        let _ = std::fs::remove_file(stage.project.path().join("made"));
    }
}

/// Git replaces the file with its settings, and Linux calls that busy. The agent hears that it can be the sandbox, and not
/// that it may write in all of the project.
#[tokio::test]
async fn what_git_cannot_change_is_named() {
    let stage = Stage::apart().await;
    plan(
        &stage,
        &[run("git config user.foo bar"), run("git remote add origin https://a.example/b"), run("git init")],
    );
    let ended = stage.run(GO).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    for got in results(&stage) {
        let says = "This may be the sandbox: it allows writing only in the project, and there not to what .git keeps";
        assert!(got.contains(says) && got.contains("unconfined_reason"), "{got}");
    }
}

/// CC-489: whoever asked for a sandbox gets no session without one, by our name and by that of Claude Code. Nothing
/// has been sent to a model then.
#[tokio::test]
async fn a_session_that_needs_a_sandbox_does_not_start_without_one() {
    for (ours, claude) in [
        (json!({"failIfUnavailable": true}), json!({})),
        (json!({}), json!({"enabled": true, "failIfUnavailable": true})),
    ] {
        let stage = Stage::apart().await;
        at_home(&stage, ".claude/settings.json", &json!({"sandbox": claude}).to_string());
        let settings = json!({"sandbox": ours}).to_string();
        let args = [GO, &["--settings", &settings]].concat();
        plan(&stage, &[run("echo ran > made")]);
        let ended = stage.end(where_nothing_is_confined(&stage, &args), None).await;
        assert_ne!(ended.code, Some(0), "{}", ended.stderr);
        assert!(
            ended.stderr.contains(
                "because `sandbox.failIfUnavailable` is on. The sandbox is unavailable on this computer: "
            ),
            "{}",
            ended.stderr
        );
        let place = if ours == json!({}) { "~/.claude/settings.json, line 1." } else { "<--settings>" };
        let what = format!("Repair that, or take the setting out of {place}");
        assert!(ended.stderr.contains(&what) && !ended.stderr.contains("needs approval"), "{}", ended.stderr);
        assert!(stage.asked().is_empty() && !stage.project.path().join("made").exists());
        // Where there is one it starts, and a command may still ask to leave it.
        let ended = stage.run(&args).await;
        assert_eq!(ended.code, Some(0), "{}", ended.stderr);
        assert!(stage.project.path().join("made").exists());
    }
}

/// F-0477: what keeps the sandbox from working is a problem that `doctor` names, and switched off is said as well.
#[tokio::test]
async fn doctor_says_whether_the_sandbox_works() {
    let stage = Stage::apart().await;
    let missing = stage.end(where_nothing_is_confined(&stage, &["doctor"]), None).await.stdout;
    let line = missing.lines().find(|line| line.contains("The sandbox is unavailable on this computer"));
    assert!(line.is_some_and(|line| line.starts_with("PROBLEM") && line.contains("sandbox")), "{missing}");
    at_home(&stage, "blinkcode/settings.json", &json!({"sandbox": {"enabled": false}}).to_string());
    let off = stage.run(&["doctor"]).await.stdout;
    assert!(off.contains("The sandbox is off, because `sandbox.enabled` is false in "), "{off}");
}

/// CC-475, CC-488: no reason leads out of the sandbox then, in any mode. What the settings name still leaves it, and
/// takes nothing along.
#[tokio::test]
async fn only_what_the_settings_name_leaves_the_sandbox() {
    let stage = Stage::apart().await;
    let claude = json!({"sandbox": {"enabled": true, "allowUnsandboxedCommands": false, "excludedCommands": ["sh out.sh *"]}});
    at_home(&stage, ".claude/settings.json", &claude.to_string());
    stage.write("out.sh", "echo x > \"$1\"");
    let home = stage.home.path().canonicalize().unwrap();
    let made = |name: &str| home.join(name);
    let to = |name: &str| format!("sh out.sh '{}'", made(name).display());
    let calls = [
        (
            "Bash",
            json!({"command": format!("echo x > '{}'", made("reason").display()), "unconfined_reason": "why not"}),
        ),
        run(&format!("{}; echo beside", to("beside"))),
        run(&to("named")),
        ("Bash", json!({"command": to("named-with-a-reason"), "unconfined_reason": "why not"})),
    ];
    plan(&stage, &calls);
    let ended = stage.run(GO).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    let got = results(&stage);
    assert_eq!(
        ["reason", "beside", "named", "named-with-a-reason"].map(|name| made(name).exists()),
        [false, false, true, true],
        "{got:?}"
    );
    assert!(got[0].contains("let only `sandbox.excludedCommands` run outside the sandbox"), "{}", got[0]);
    assert!(got[1].contains("beside"), "the whole line stays inside: {}", got[1]);
}

/// CC-481, CC-482: what somebody has closed by Claude Code's names no command gets to see.
#[tokio::test]
async fn files_and_variables_that_claude_code_hides_are_hidden() {
    let stage = Stage::apart().await;
    let claude = json!({"sandbox": {"credentials": {
        "files": [{"path": "~/pw.txt", "mode": "deny"}, {"path": "./beside.txt", "mode": "mask"}],
        "envVars": [{"name": "HARMLESS", "mode": "deny"}, {"name": "OTHER", "mode": "mask"}],
    }}, "env": {"OTHER": "maple"}});
    at_home(&stage, ".claude/settings.json", &claude.to_string());
    at_home(&stage, "pw.txt", "maple");
    at_home(&stage, ".claude/beside.txt", "maple");
    stage.write("look.sh", "cat ~/pw.txt ~/.claude/beside.txt; echo \"[$HARMLESS$OTHER]\"; echo \"$PLAIN\"");
    plan(&stage, &[run("sh look.sh")]);
    let mut command = stage.command(GO);
    command.env("HARMLESS", "maple").env("PLAIN", "birch");
    let ended = stage.end(command, None).await;
    let got = results(&stage).concat();
    assert!(!got.contains("maple") && got.contains("[]") && got.contains("birch"), "{got}");
    assert!(ended.stderr.contains("`OTHER` can't be masked here"), "{}", ended.stderr);
}

/// What protects in another way than Claude Code's settings say is said once for each state of the file. What only opens
/// something there is nothing to hear at a start.
#[tokio::test]
async fn what_protects_in_another_way_is_said_once() {
    const ASKS: &str = "`sandbox.filesystem.ask` stay closed to commands";
    let stage = Stage::apart().await;
    let write = |more: Value| {
        let mut settings = json!({"sandbox": {"enabled": false, "filesystem": {"ask": ["~/Notes"]}}});
        settings.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        at_home(&stage, ".claude/settings.json", &settings.to_string());
    };
    let says = async |args: &[&str]| {
        plan(&stage, &[]);
        let ended = stage.run(args).await;
        assert!(!ended.stderr.contains("sandbox.enabled"), "{}", ended.stderr);
        ended.stderr.contains(ASKS)
    };
    write(json!({}));
    assert!(says(&[GO, &["--no-session-persistence"]].concat()).await, "nothing is kept of such a run");
    assert_eq!([says(GO).await, says(GO).await], [true, false]);
    write(json!({"language": "german"}));
    assert!(!says(GO).await, "a line beside it changes nothing about it");
    write(
        json!({"sandbox": {"filesystem": {"ask": ["~/Notes"]}, "credentials": {"envVars": [{"name": "A", "mode": "mask"}]}}}),
    );
    assert_eq!([says(GO).await, says(GO).await], [true, false]);
    write(json!({}));
    let doctor = stage.run(&["doctor"]).await;
    for said in [ASKS, "`sandbox.enabled` switches the sandbox off only in Blink Code's own settings"] {
        assert!(doctor.stdout.contains(said), "{}", doctor.stdout);
    }
}

/// A script sees in the first line what holds the commands, and a person in the status line when
/// nothing does.
#[tokio::test(flavor = "multi_thread")]
async fn a_run_says_what_holds_its_commands() {
    let stage = Stage::apart().await;
    let json = [GO, &["--output-format", "stream-json"]].concat();
    let required = [&json[..], &["--settings", r#"{"sandbox": {"required": true}}"#]].concat();
    let asks = ["-p", "go", "--output-format", "stream-json"];
    let cases = [
        (stage.command(&json), "sandbox", ""),
        (where_nothing_is_confined(&stage, &json), "outside", "sandbox is unavailable on this computer"),
        (
            where_nothing_is_confined(&stage, &required),
            "none",
            "Settings block all commands without a sandbox",
        ),
        // Nobody is there to say yes to a change, and what only reads still runs.
        (where_nothing_is_confined(&stage, &asks), "outside", "sandbox is unavailable on this computer"),
    ];
    for (index, (command, held, because)) in cases.into_iter().enumerate() {
        let is_asked = index == 3;
        plan(&stage, &[run("echo ran > made"), run("echo it runs")]);
        let ended = stage.end(command, None).await;
        let first = &ended.lines()[0];
        assert_eq!(first["commands"], held, "{first}");
        assert_eq!(first["commands_because"].is_string(), held != "sandbox", "{first}");
        assert!(first["commands_because"].as_str().unwrap_or_default().contains(because), "{first}");
        let made = std::fs::remove_file(stage.project.path().join("made")).is_ok();
        assert_eq!(made, held != "none" && !is_asked, "what it says is what happens");
        assert_eq!(results(&stage)[1] == "it runs\n", held != "none", "{:?}", results(&stage));
    }

    // Also in a plan, where no command runs without walls: the next mode is one key away.
    let off = ["--settings", r#"{"sandbox": {"enabled": false}}"#];
    let plans = [&off[..], &["--permission-mode", "plan"]].concat();
    for (args, is_shown) in [(&off[..], true), (&plans, true), (&[], false)] {
        stage.model.push(Reply::text("Hello."));
        let terminal = open(&stage, args);
        say(&terminal, "hi");
        terminal.wait_for("Hello.").unwrap();
        if is_shown {
            terminal.wait_for("No sandbox").unwrap();
        }
        assert_eq!(terminal.screen().contains("No sandbox"), is_shown, "{}", terminal.screen());
    }
}

/// The program inside another sandbox that takes away what it needs for its own.
fn where_nothing_is_confined(stage: &Stage, args: &[&str]) -> tokio::process::Command {
    behind(stage, args, |command| {
        for place in ["/usr/bin/bwrap", "/bin/bwrap", "/usr/local/bin/bwrap"] {
            if let Ok(real) = Path::new(place).canonicalize() {
                command.args(["--ro-bind", "/dev/null", real.to_str().unwrap()]);
            }
        }
    })
}

/// Edits go through from the start where nothing waits for a yes, commands are confined and
/// changes can be taken back. Without one of the three each edit is asked about, and so it is in
/// the home folder.
#[tokio::test]
async fn the_mode_a_session_starts_in() {
    let stage = Stage::apart().await;
    let json = ["-p", "go", "--output-format", "stream-json"];
    let settings = |text: &'static str| [&json[..], &["--settings", text]].concat();
    let trusted = [&json[..], &["--trust"]].concat();
    let mut at_home = stage.command(&trusted);
    at_home.current_dir(stage.home.path());
    let cases = [
        (where_nothing_is_confined(&stage, &json), "default"),
        (stage.command(&json), "accept-edits"),
        (stage.command(&settings(r#"{"sessions": {"undo": false}}"#)), "default"),
        (stage.command(&settings(r#"{"sandbox": {"enabled": false}}"#)), "default"),
        (at_home, "default"),
        // Whoever says which one gets it.
        (stage.command(&settings(r#"{"permissions": {"defaultMode": "default"}}"#)), "default"),
        (stage.command(&[&json[..], &["--permission-mode", "plan"]].concat()), "plan"),
    ];
    check_modes(&stage, 0, cases).await;
    bring_a_hook(&stage);
    let cases = [(stage.command(&json), "default"), (stage.command(&trusted), "accept-edits")];
    check_modes(&stage, 10, cases).await;
}

async fn check_modes<const N: usize>(
    stage: &Stage,
    first: usize,
    cases: [(tokio::process::Command, &str); N],
) {
    for (at, (command, mode)) in cases.into_iter().enumerate() {
        let new = format!("new-{}", first + at);
        plan(stage, &[("Write", json!({"file_path": new, "content": "x"}))]);
        let ended = stage.end(command, None).await;
        assert_eq!(ended.lines()[0]["permission_mode"], mode, "case {at}: {}", ended.stderr);
        assert_eq!(stage.project.path().join(new).exists(), mode == "accept-edits", "case {at}");
    }
}

/// A start doesn't wait for the trial of the sandbox when it worked the last time. When it then
/// fails all the same, the session asks first again and says why, and the next one waits.
#[tokio::test]
async fn a_remembered_sandbox_that_is_gone_is_noticed() {
    let stage = Stage::apart().await;
    let json = ["-p", "go", "--output-format", "stream-json"];
    // The same files as before, and no walls inside these walls.
    let gone = || behind(&stage, &json, |bwrap| _ = bwrap.args(["--unshare-user", "--disable-userns"]));
    let mut seen = Vec::new();
    for command in [gone(), stage.command(&json), gone(), gone()] {
        let make = hidden(&stage, "echo ran > made");
        plan(&stage, &[make.clone(), make]);
        let ended = stage.end(command, None).await;
        let lines = ended.lines();
        let changed: Vec<_> = lines
            .iter()
            .filter(|line| line["type"] == "permission_mode_changed")
            .map(|line| &line["mode"])
            .collect();
        let says_why = lines.iter().any(|line| {
            line["type"] == "notice" && line["text"].as_str().unwrap().contains("Edits now need approval too")
        });
        seen.push((lines[0]["permission_mode"].as_str().unwrap().to_owned(), json!(changed), says_why));
        let made = stage.project.path().join("made");
        assert_eq!(std::fs::remove_file(made).is_ok(), seen.len() == 2, "no command runs without walls");
    }
    let waited = ("default".to_owned(), json!([]), false);
    assert_eq!(seen[0], waited, "nothing is remembered yet");
    assert_eq!(seen[1], ("accept-edits".to_owned(), json!([]), false));
    assert_eq!(seen[2], ("accept-edits".to_owned(), json!(["default"]), true));
    assert_eq!(seen[3], waited, "a failure is not remembered as anything");
}

/// The screen never shows a mode that turns out to be another.
#[tokio::test(flavor = "multi_thread")]
async fn the_screen_shows_the_mode_it_starts_in() {
    let stage = Stage::apart().await;
    for (args, mode) in [(&[][..], "Accept edits"), (ASKS, "Ask first"), (GO_ON, "Full access")] {
        let terminal = open(&stage, args);
        terminal.wait_for(mode).unwrap();
        let drawn = String::from_utf8_lossy(&terminal.raw_output()).into_owned();
        assert!(mode == "Ask first" || !drawn.contains("Ask first"), "{args:?}");
    }
}

const ASKS: &[&str] = &["--permission-mode", "default"];
const GO_ON: &[&str] = &["--dangerously-skip-permissions"];

/// F-0522
#[tokio::test]
async fn a_command_has_a_time_limit_and_is_not_lost_at_its_end() {
    let stage = Stage::apart().await;
    let slow = json!({"command": format!("echo early; {}; echo late", until("go")), "timeout": 1000});
    let wait = ("BashOutput", json!({"shell_id": "shell_2", "timeout": 60000}));
    plan(&stage, &[run("echo out; echo err >&2; exit 3"), ("Bash", slow), wait]);
    let (ended, ()) = tokio::join!(stage.run(GO), make_when_asked(&stage, 3, "go"));
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    let got = results(&stage);
    assert_eq!(got[0], "out\nerr\n[exit code 3]");
    assert!(got[1].contains("early\n[It still runs after 1 s"), "{}", got[1]);
    assert!(got[1].contains("It ends with your last answer"), "{}", got[1]);
    assert!(got[2].contains("late") && got[2].contains("exit code 0"), "{}", got[2]);
}

/// F-0523
#[tokio::test]
async fn the_next_command_starts_where_the_last_one_ended() {
    let stage = Stage::apart().await;
    std::fs::create_dir(stage.project.path().join("sub")).unwrap();
    let got = call(&stage, &[run("cd sub"), run("pwd"), run("cd /"), run("pwd")]).await;
    let sub = stage.project.path().canonicalize().unwrap().join("sub");
    assert_eq!(Path::new(got[1].trim()).canonicalize().unwrap(), sub);
    assert_eq!((&*got[2], &*got[3]), ("[you are now in /]\n", "/\n"));
}

/// F-0524: the next command can read the whole output, and nothing else that is ours.
#[tokio::test]
async fn a_long_output_is_kept_whole() {
    let stage = Stage::apart().await;
    let make = "for i in $(seq 1 5000); do echo \"row $i\"; done";
    plan(&stage, &[run(make)]);
    let args = [PLAIN, &["--session-id", "mine"]].concat();
    assert_eq!(stage.run(&args).await.code, Some(0));
    let short = results(&stage).remove(0);
    assert!(short.len() < 31_000 && short.starts_with("row 1\n") && short.contains("row 5000\n"));
    let file = short.split("The whole output is in ").nth(1).unwrap().split(" …]").next().unwrap();
    let whole: String = (1..=5000).map(|n| format!("row {n}\n")).collect();
    assert!(whole.len() > 40_000);
    assert_eq!(std::fs::read_to_string(file).unwrap(), whole);

    // In the same session, as a model would.
    let more =
        |text: &str| stage.model.push(Reply::tool_calls(&[("again", "Bash", json!({"command": text}))]));
    more(&format!("tail -n 1 '{file}'"));
    stage.write("look.sh", &format!("cat '{}'", at_home(&stage, "blinkcode/data/secret", "SECRET")));
    more("sh look.sh");
    stage.model.push(Reply::text("Done."));
    let ended = stage.run(&["-p", "go on", "--resume", "mine"]).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    let got = results(&stage);
    assert_eq!(got[1], "row 5000\n");
    assert!(got[2].contains("[exit code") && !got[2].contains("SECRET"), "{}", got[2]);
}

/// All saved outputs together have a limit. A command can write among those of its session, and
/// whatever it puts there costs no other session its own.
#[tokio::test]
async fn a_session_never_costs_another_one_its_outputs() {
    let stage = Stage::apart().await;
    let old = |name: &str, length: u64, days: u64| {
        let path = at_home(&stage, &format!("blinkcode/data/sessions/p/{name}"), "kept\n");
        let file = std::fs::File::options().write(true).open(&path).unwrap();
        file.set_len(length).unwrap();
        file.set_modified(std::time::SystemTime::now() - Duration::from_secs(days * 86_400)).unwrap();
        std::path::PathBuf::from(path)
    };
    // Older than everything of the session that has far too much. On some disks it really counts.
    let victim = old("good.out/commands/shell_1.txt", 5, 30);
    old("bad.out/commands/shell_1.txt", 1 << 40, 9);
    old("bad.out/commands/shell_2.txt", 1 << 40, 8);
    let got = call(&stage, &[run("for i in $(seq 1 5000); do echo \"row $i\"; done")]).await;
    assert!(got[0].contains("The whole output is in "), "{}", got[0]);
    assert!(victim.exists());
}

/// A disk that is almost full: the saved part stops growing, and the result says so. The command
/// and its end are there all the same.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn an_output_never_fills_the_disk() {
    let stage = Stage::apart().await;
    let data = stage.home.path().join("blinkcode");
    std::fs::create_dir(&data).unwrap();
    // 60 MB of output for a disk of 50, of which a tenth has to stay free.
    let print = "echo first; yes $'one line of text\\nthe other line' | head -c 60000000; echo; echo last";
    plan(&stage, &[run(print)]);
    let small = |bwrap: &mut tokio::process::Command| {
        bwrap.args(["--size", "50000000", "--tmpfs", data.to_str().unwrap()]);
    };
    let mut command = behind(&stage, GO, small);
    command.env_remove("BLINKCODE_TEST_ANY_DISK");
    let ended = stage.end(command, None).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    let got = results(&stage).remove(0);
    assert!(got.contains("Only the first ") && got.contains("(the disk is almost full, "), "{got:.12000}");
    assert!(got.starts_with("first\n") && got.trim_end().ends_with("last"));
}

/// F-0525
#[tokio::test]
async fn a_background_command_reports_its_end() {
    let stage = Stage::apart().await;
    let start = |command: &str| ("Bash", json!({"command": command, "run_in_background": true}));
    let (_, server) = start("exec sleep 30");
    let (_, build) = start(&format!("{}; echo built; exit 4", until("go")));
    stage.model.push(Reply::tool_calls(&[("a", "Bash", server), ("b", "Bash", build)]));
    stage.model.push(Reply::text("Both run."));
    stage.model.push(Reply::tool_calls(&[("c", "KillShell", json!({"shell_id": "shell_1"}))]));
    stage.model.push(Reply::text("Done."));
    let (ended, ()) = tokio::join!(stage.run(GO), make_when_asked(&stage, 2, "go"));
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    let asked = stage.asked();
    assert_eq!(asked.len(), 4, "nobody asks in between");
    let at_once = results(&stage);
    assert!(at_once[0].contains("shell_1 runs in the background"), "{}", at_once[0]);
    let told = last_text(&asked[2]);
    assert!(told.contains("shell_2") && told.contains("exit code 4") && told.contains("built"), "{told}");
}

/// F-0474: what the agent starts to try out its work, its next command finds, though each command has walls
/// of its own.
#[tokio::test]
async fn a_command_reaches_the_server_that_another_started() {
    let stage = Stage::apart().await;
    let serve = "import socket\ns = socket.create_server(('127.0.0.1', 0))\n\
                 open('port', 'w').write(str(s.getsockname()[1]))\nprint('up', flush=True)\n\
                 while True: s.accept()[0].send(b'SERVED')\n";
    stage.write("serve.py", serve);
    let ask = "import socket\nplace = ('127.0.0.1', int(open('port').read()))\n\
               print(socket.create_connection(place, 5).recv(9))\n";
    stage.write("ask.py", ask);
    let server = json!({"command": "python3 serve.py", "run_in_background": true, "wake_on": "up"});
    let end = ("KillShell", json!({"shell_id": "shell_1"}));
    let got = call(&stage, &[("Bash", server), run("python3 ask.py"), end]).await;
    assert!(got[1].contains("SERVED"), "{got:?}");
}

/// macOS gives the variables of a program to every other one. Ours hides its own first of all, so a command
/// finds none of the keys that the person's shell exports. What it has as arguments shows that it looked at
/// the right one.
#[cfg(target_os = "macos")]
#[tokio::test]
async fn no_command_can_read_the_variables_of_the_program() {
    let stage = Stage::apart().await;
    let look = "import ctypes, sys\n\
                call, size = ctypes.CDLL(None).sysctl, ctypes.c_size_t(1 << 20)\n\
                name, text = (ctypes.c_int * 3)(1, 49, int(sys.argv[1])), ctypes.create_string_buffer(1 << 20)\n\
                print(call(name, 3, text, ctypes.byref(size), None, 0), b'bypass' in text.raw, b'maple' in text.raw)\n";
    stage.write("look.py", look);
    plan(&stage, &[run("python3 look.py $PPID")]);
    let mut command = stage.command(GO);
    command.env("EXPORTED_TOKEN", "maple");
    let ended = stage.end(command, None).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    // Where System Integrity Protection is off, the system hides nothing, and `doctor` says so.
    let doctor = stage.command(&["doctor"]).output().await.unwrap().stdout;
    let is_shown = String::from_utf8_lossy(&doctor).contains("can't hide the variables");
    let status = std::process::Command::new("/usr/bin/csrutil").arg("status").output().unwrap().stdout;
    assert_eq!(is_shown, !String::from_utf8_lossy(&status).contains("enabled"));
    assert_eq!(results(&stage), [format!("0 True {}\n", if is_shown { "True" } else { "False" })]);
}

/// What stays beside Blink Code for the whole session shows its variables all that time, such as `npx`.
#[cfg(target_os = "macos")]
#[tokio::test]
async fn doctor_names_a_parent_that_shows_keys() {
    let stage = Stage::apart().await;
    let ours = stage.command(&["doctor"]);
    let mut parent = tokio::process::Command::new("python3");
    parent.args(["-c", "import subprocess, sys; sys.exit(subprocess.call(sys.argv[1:]))"]);
    parent.arg(ours.as_std().get_program()).args(ours.as_std().get_args()).env_clear();
    let variables = ours.as_std().get_envs().filter_map(|(name, value)| Some((name, value?)));
    let said = parent.envs(variables).env("EXPORTED_TOKEN", "maple").output().await.unwrap();
    let said = String::from_utf8_lossy(&said.stdout).into_owned();
    let named = said.lines().find(|line| line.contains("EXPORTED_TOKEN")).unwrap_or_else(|| panic!("{said}"));
    assert!(named.starts_with("note") && named.to_lowercase().contains("python"), "{named}");
    assert!(named.contains("to every command") && !said.contains("maple"), "{said}");
}

/// While a command runs, the sandbox puts empty folders and files into the project, where nothing may be made.
/// They are no change of anybody: no receipt, no word about checking, and nothing to take back.
#[tokio::test]
async fn a_command_that_only_runs_changed_nothing() {
    let stage = Stage::apart().await;
    // It goes on in the background after a second, and the run ends beside it.
    let calls = [("Bash", json!({"command": "exec sleep 600", "timeout": 1000})), run("ls -A")];
    plan(&stage, &calls);
    let ended = stage.run(&[GO, &["--output-format", "json"]].concat()).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    let got = results(&stage);
    if cfg!(target_os = "linux") {
        assert!(got[1].contains(".agents") && got[1].contains(".vscode"), "nothing stood in: {}", got[1]);
    }
    assert!(!got.concat().contains("not checked yet"), "{got:#?}");
    let files = &ended.result()["receipt"]["files"];
    assert_eq!([&files["created"], &files["changed"], &files["deleted"]], [0, 0, 0], "{files}");
}

/// A script has its answer, so a command that only took too long doesn't hold it up. The model was told
/// so, and can wait for one it needs: see the test before.
#[tokio::test]
async fn a_run_does_not_wait_for_a_command_that_took_too_long() {
    let stage = Stage::apart().await;
    plan(&stage, &[("Bash", json!({"command": "echo $$ > pid; exec sleep 600", "timeout": 1000}))]);
    let ended = tokio::time::timeout(Duration::from_secs(30), stage.run(GO)).await.expect("the run ends");
    assert_eq!((ended.code, ended.stdout.as_str()), (Some(0), "Done.\n"), "{}", ended.stderr);
    assert!(ended.stderr.contains("shell_1 still ran and ends with this run"), "{}", ended.stderr);
}

/// While a command runs, empty folders stand where protected files are missing. The settings are read
/// again just then, and what the person changed in them counts, without a word about those folders.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn nobody_hears_of_the_folders_that_protect_a_project() {
    let stage = Stage::apart().await;
    stage.write("a.txt", "a");
    let waits = json!({"command": until("go"), "run_in_background": true});
    stage.model.push(Reply::tool_calls(&[("a", "Bash", waits)]));
    let read = Reply::tool_calls(&[("b", "Read", json!({"file_path": "a.txt"}))]);
    stage.model.push(read.with_pause(Duration::from_millis(500)));
    ["It runs.", "Hi.", "Done."].iter().for_each(|text| stage.model.push(Reply::text(text)));
    let meanwhile = async {
        stage.until_asked(2).await;
        for name in [".mcp.json", ".claude", ".agents", ".vscode", ".blinkcode"] {
            assert!(stage.project.path().join(name).is_dir(), "{name}, or this test shows nothing");
        }
        at_home(&stage, "blinkcode/settings.json", r#"{"permissions": {"deny": ["Read(a.txt)"]}}"#);
        stage.until_asked(3).await;
        let other = stage.run(PLAIN).await;
        stage.write("go", "");
        other
    };
    let (first, second) = tokio::join!(stage.run(GO), meanwhile);
    assert_eq!(first.stdout, "Done.\n", "{}", first.stderr);
    assert!(first.stderr.starts_with("Read was refused."), "the changed setting counts: {}", first.stderr);
    assert_eq!(first.stderr.lines().count(), 1, "and nothing else is said: {}", first.stderr);
    assert_eq!((second.stdout.as_str(), second.stderr.as_str()), ("Hi.\n", ""));
}

/// The model looked into these folders, and took them for a part of the project.
#[cfg(target_os = "linux")]
#[tokio::test(flavor = "multi_thread")]
async fn the_model_hears_once_which_folders_are_only_of_the_sandbox() {
    let words = "[Only there, and empty, because of the sandbox: ";
    let stage = Stage::apart().await;
    stage.write(".vscode/tasks.json", "{}");
    let got = call_with(&stage, PLAIN, &[run("echo hello"), run("ls -A"), run("ls -A .claude")]).await;
    let (said, told) = got[1].split_once(words).unwrap();
    assert!(said.contains(".claude\n") && told.contains("`.claude`"), "{got:?}");
    assert!(said.contains(".vscode\n") && !told.contains(".vscode"), "the project has that one: {got:?}");
    assert!(!got[0].contains(words) && !got[2].contains(words), "{got:?}");

    // The person sees what the command printed, and nothing else.
    plan(&stage, &[run("ls -A")]);
    let terminal = open(&stage, &[]);
    say(&terminal, "look");
    terminal.wait_for("Done.").unwrap();
    terminal.press(Key::Ctrl('o')).unwrap();
    let screen = terminal.wait_for(".claude").unwrap();
    assert!(screen.contains(".mcp.json") && !screen.contains("because of"), "{screen}");
    assert_eq!(results(&stage)[0].matches(words).count(), 1);
}

/// F-0526
#[tokio::test]
async fn a_background_command_is_looked_at_and_ended_with_its_children() {
    let stage = Stage::apart().await;
    let beat = "(while true; do echo x >> beat; sleep 0.1; done) & echo up; sleep 60";
    let calls = [
        ("Bash", json!({"command": beat, "run_in_background": true, "wake_on": "up"})),
        ("BashOutput", json!({"shell_id": "shell_1", "timeout": 1})),
        ("KillShell", json!({"shell_id": "shell_1"})),
        run("wc -l < beat; sleep 1; wc -l < beat"),
    ];
    let got = call(&stage, &calls).await;
    assert!(got[0].starts_with("up\n"), "{}", got[0]);
    assert!(got[1].contains("it runs since"), "{}", got[1]);
    assert!(got[2].contains("shell_1") && got[2].contains("up"), "the last lines: {}", got[2]);
    let beats: Vec<&str> = got[3].lines().collect();
    assert!(beats.len() == 2 && beats[0] == beats[1], "its child still runs: {beats:?}");
}

/// F-0481: a stop ends the script, its child and its grandchild, in the sandbox and outside.
#[tokio::test(flavor = "multi_thread")]
async fn a_stop_ends_everything_a_command_started() {
    let stage = Stage::apart().await;
    let beat = |name: &str| format!("while true; do date +%s%N > {name}; sleep 0.1; done");
    // Nobody waits for the two in the background, and one of them has a parent that is gone.
    let script = format!(
        "({} & {}) & ( ({}) & ) ; {}",
        beat("child"),
        beat("grandchild"),
        beat("orphan"),
        beat("script")
    );
    let names = ["child", "grandchild", "orphan", "script"];
    for (args, call) in [(&[][..], run(&script)), (GO_ON, outside(&script))] {
        names.iter().for_each(|name| _ = std::fs::remove_file(stage.project.path().join(name)));
        stage.model.push(Reply::tool_calls(&[("c", call.0, call.1)]));
        let terminal = open(&stage, args);
        say(&terminal, "run it");
        let all_beat = || names.iter().all(|name| stage.project.path().join(name).exists());
        terminal.wait_until("all four to run", |_| all_beat()).unwrap();
        terminal.press(Key::Escape).unwrap();
        terminal.wait_until("the turn to end", |screen| !screen.contains("esc stop")).unwrap();
        let beats = || names.map(|name| stage.read(name));
        // The hint on the screen can go before the last of them has ended.
        let silent = async {
            loop {
                let last = beats();
                tokio::time::sleep(Duration::from_secs(1)).await;
                if beats() == last {
                    return;
                }
            }
        };
        let silent = tokio::time::timeout(HANGS, silent).await;
        assert!(silent.is_ok(), "something still runs: {args:?}");
    }
}

/// F-0527
#[tokio::test(flavor = "multi_thread")]
async fn a_program_that_asks_gets_its_answer_after_a_yes() {
    let stage = Stage::apart().await;
    let ask = "read -p 'Go on? ' a; echo \"got <$a>\"";
    let start = json!({"command": ask, "tty": true, "unconfined_reason": "it installs"});
    let calls = [("Bash", start), ("BashOutput", json!({"shell_id": "shell_1", "input": "y\n"}))];
    plan(&stage, &calls);
    let terminal = open(&stage, &[]);
    say(&terminal, "install it");
    for _ in 0..2 {
        // The question itself, and not what is left of the one before.
        terminal.wait_for("Run this outside the sandbox?").unwrap();
        say_yes(&terminal);
        terminal.wait_until("the question to go", |screen| !screen.contains("Run this outside")).unwrap();
    }
    terminal.wait_for("Done.").unwrap();
    let got = results(&stage);
    assert!(got[0].contains("Go on?") && got[0].contains("waits, perhaps for input"), "{}", got[0]);
    assert!(got[1].contains("got <y>"), "{}", got[1]);
}

/// F-0528
#[tokio::test]
async fn nothing_found_is_no_failure() {
    let stage = Stage::apart().await;
    stage.write("f", "text\n");
    plan(&stage, &[run("grep nomatch f"), run("false")]);
    let ended = stage.run(&[GO, &["--output-format", "stream-json"]].concat()).await;
    let failed: Vec<bool> = ended
        .lines()
        .iter()
        .filter(|line| line["type"] == "tool_finished")
        .map(|line| line["result"]["is_error"] == true)
        .collect();
    assert_eq!(failed, [false, true]);
}

/// F-0529: each of two lines, and each of two messages, wakes the model once.
#[tokio::test]
async fn a_line_or_a_message_wakes_the_model() {
    use tokio::io::AsyncWriteExt;
    let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let listens =
        format!("exec 3<>/dev/tcp/{}; cat <&3", server.local_addr().unwrap().to_string().replace(':', "/"));
    let prints = format!(
        "echo ready; {}; echo ready one; {}; echo ready two; echo not this; {}",
        until("a"),
        until("b"),
        until("c")
    );
    for (command, reason) in [(prints, None), (listens, Some("a local server"))] {
        let stage = Stage::apart().await;
        let input = json!({"command": command, "run_in_background": true, "wake_on": "^ready",
            "unconfined_reason": reason});
        stage.model.push(Reply::tool_calls(&[("a", "Bash", input)]));
        ["Waiting.", "One.", "Two.", "Done."].iter().for_each(|text| stage.model.push(Reply::text(text)));
        let happens = async {
            let mut line = if reason.is_some() { Some(server.accept().await.unwrap().0) } else { None };
            // The first line comes at once, so the call doesn't wait for one.
            if let Some(line) = &mut line {
                line.write_all(b"ready\n").await.unwrap();
            }
            for (times, name, message) in [(2, "a", "ready one\n"), (3, "b", "ready two\n"), (4, "c", "")] {
                make_when_asked(&stage, times, name).await;
                if let Some(line) = &mut line {
                    line.write_all(message.as_bytes()).await.unwrap();
                }
            }
        };
        let (ended, ()) = tokio::join!(stage.run(GO), happens);
        assert_eq!(ended.code, Some(0), "{}", ended.stderr);
        let told: Vec<String> = stage.asked().iter().skip(1).map(last_text).collect();
        assert_eq!(told.len(), 4, "the start, two events and the end: {told:#?}");
        assert!(told[0].starts_with("ready\n[shell_1"), "{told:#?}");
        assert!(told[1].contains("printed:\nready one\n("), "{told:#?}");
        assert!(told[2].contains("printed:\nready two\n("), "{told:#?}");
        assert!(told[3].contains("ended with exit code 0"), "{told:#?}");
    }
}

/// F-0542: the server runs code of the project, and nobody is asked about it. So it needs a folder
/// without anything that waits for a yes, and walls, or the mode that asks about nothing.
#[tokio::test]
async fn an_edit_brings_back_the_errors_it_makes() {
    let stage = Stage::apart().await;
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/../tools/tests/support/language_server.py");
    let server = at_home(&stage, "bin/gopls", &format!("#!/bin/sh\nexec python3 '{script}' quick\n"));
    std::fs::set_permissions(&server, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    stage.write("go.mod", "module test\n");
    let path = format!("{}/bin:{}", stage.home.path().display(), std::env::var("PATH").unwrap());
    let edit =
        |old: &str, new: &str| ("Edit", json!({"file_path": "a.go", "old_string": old, "new_string": new}));
    let edits = ["-p", "go", "--permission-mode", "acceptEdits"];
    let off = ["--settings", r#"{"sandbox": {"enabled": false}}"#];
    let cases = [
        (edits.to_vec(), false, true),
        ([&edits[..], &off].concat(), false, false),
        ([GO, &off].concat(), false, true),
        (edits.to_vec(), true, false),
        ([&edits[..], &["--trust"]].concat(), true, true),
    ];
    for (args, brings, is_told) in cases {
        if brings {
            bring_a_hook(&stage);
        }
        stage.write("a.go", "BAD before\none\ntwo\n");
        plan(&stage, &[edit("one", "BAD one"), edit("two", "2")]);
        let mut command = stage.command(&args);
        command.env("PATH", &path);
        assert_eq!(stage.end(command, None).await.code, Some(0));
        let got = results(&stage);
        assert_eq!(got[0].contains("a.go:2: this is bad"), is_told, "{args:?} {brings}: {}", got[0]);
        assert!(!got[0].contains("a.go:1:") && !got[1].contains("New errors"), "{got:?}");
    }
}

/// A plugin says how to start a language server for files we know nothing of. The person sees
/// it before the install.
#[tokio::test]
async fn a_plugin_brings_a_language_server() {
    let stage = Stage::apart().await;
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/../tools/tests/support/language_server.py");
    let server = at_home(&stage, "bin/toy-server", &format!("#!/bin/sh\nexec python3 '{script}' \"$@\"\n"));
    std::fs::set_permissions(&server, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let entry = json!({"toy": {"command": "toy-server", "args": ["quick"], "extensionToLanguage": {".toy": "toy"}},
        "far": {"command": "./own-server", "extensionToLanguage": {".far": "far"}}});
    at_home(&stage, "toy-lsp/.lsp.json", &entry.to_string());
    let folder = stage.home.path().join("toy-lsp");
    let ended = stage.run(&["plugin", "install", folder.to_str().unwrap(), "--yes"]).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    assert!(ended.stderr.contains("language server toy: toy-server quick"), "{}", ended.stderr);
    assert!(ended.stderr.contains("The language server far isn't used: only programs"), "{}", ended.stderr);
    stage.write("a.toy", "BAD before\none\n");
    plan(&stage, &[("Edit", json!({"file_path": "a.toy", "old_string": "one", "new_string": "BAD one"}))]);
    let mut command = stage.command(&["-p", "go", "--permission-mode", "acceptEdits"]);
    command.env("PATH", format!("{}/bin:{}", stage.home.path().display(), std::env::var("PATH").unwrap()));
    let ended = stage.end(command, None).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    assert!(!ended.stderr.contains("server"), "nothing more is said of it: {}", ended.stderr);
    assert!(results(&stage)[0].contains("a.toy:2: this is bad"), "{}", results(&stage)[0]);
}

/// F-0543: the real `gofmt`, and one the person names. A file that wasn't laid out before stays as
/// it is. Nobody is asked about a formatter: without walls only the named one runs, or all in the
/// mode that asks about nothing, and none where something waits for a yes.
#[tokio::test]
async fn an_edit_is_laid_out_by_the_formatter() {
    let stage = Stage::apart().await;
    let laid_out = "package a\n\nfunc a() {\n\tprintln(1)\n}\n";
    let edit = |file: &str| {
        let new = "println(1)\n  println( 2 )";
        ("Edit", json!({"file_path": file, "old_string": "println(1)", "new_string": new}))
    };
    let calls = [
        edit("a.go"),
        ("Read", json!({"file_path": "a.go"})),
        ("Write", json!({"file_path": "new.go", "content": "package a\nfunc  b( ) { }\n"})),
        edit("untidy.go"),
        edit("a.txt"),
        ("Write", json!({"file_path": "a.list", "content": "b\na\n"})),
    ];
    let edits = ["-p", "go", "--permission-mode", "acceptEdits"];
    let named = ["--settings", r#"{"formatters": {"list": "sort"}}"#];
    let off = ["--settings", r#"{"sandbox": {"enabled": false}}"#];
    let cases = [
        ([&edits[..], &named].concat(), false, true, true),
        ([&edits[..], &named, &off].concat(), false, false, true),
        ([GO, &named, &off].concat(), false, true, true),
        ([&edits[..], &named].concat(), true, false, false),
    ];
    for (args, brings, found, named) in cases {
        if brings {
            bring_a_hook(&stage);
        }
        for file in ["a.go", "a.txt"] {
            stage.write(file, laid_out);
        }
        stage.write("untidy.go", "package a\nfunc a() {println(1)}\n");
        let _ = std::fs::remove_file(stage.project.path().join("new.go"));
        let _ = std::fs::remove_file(stage.project.path().join("a.list"));
        let got = call_with(&stage, &args, &calls).await;
        let as_written = laid_out.replace("println(1)", "println(1)\n  println( 2 )");
        assert_eq!(stage.read("a.txt"), as_written, "no formatter knows this ending");
        assert_eq!(stage.read("untidy.go"), "package a\nfunc a() {println(1)\n  println( 2 )}\n");
        if found {
            assert_eq!(stage.read("a.go"), laid_out.replace("println(1)", "println(1)\n\tprintln(2)"));
            let told = &got[0];
            assert!(told.contains("gofmt then changed it:") && told.contains("+\tprintln(2)"), "{told}");
            assert!(got[1].contains("\tprintln(2)"), "{}", got[1]);
            assert_eq!(stage.read("new.go"), "package a\n\nfunc b() {}\n");
        } else {
            assert_eq!(stage.read("a.go"), as_written, "{args:?}");
        }
        assert_eq!(stage.read("a.list"), if named { "a\nb\n" } else { "b\na\n" }, "{args:?}");
    }
}

/// One that hangs costs one wait, not one at every edit.
#[tokio::test]
async fn a_formatter_that_hangs_is_left_out_from_then_on() {
    let stage = Stage::apart().await;
    let write = |file: &str| ("Write", json!({"file_path": file, "content": "b\na\n"}));
    let named = r#"{"formatters": {"list": "echo run >> runs; sleep 60"}}"#;
    let got =
        call_with(&stage, &[GO, &["--settings", named]].concat(), &[write("a.list"), write("b.list")]).await;
    assert!(got[0].contains("took more than 5 s"), "{}", got[0]);
    assert_eq!(got[1], "Created b.list, 2 lines.");
    assert_eq!((stage.read("a.list"), stage.read("runs")), ("b\na\n".into(), "run\n".into()));
}

/// A temporary folder that commands may write to, as `/tmp` is on Linux.
fn shared_folder(command: &mut tokio::process::Command) -> tempfile::TempDir {
    let folder = tempfile::tempdir_in("/tmp").unwrap();
    command.env("TMPDIR", folder.path());
    folder
}

/// What a hook of the person hands on counts outside the sandbox too, so no command may put a word in,
/// even one that runs beside the hook and knows where it writes.
#[tokio::test]
async fn a_command_never_writes_what_a_hook_hands_on() {
    for more in [&[][..], &["--no-session-persistence"]] {
        let stage = Stage::apart().await;
        let hook = "echo 'export OWN=mine' >> \"$CLAUDE_ENV_FILE\"; rm -f tried; echo \"$CLAUDE_ENV_FILE\" > place; \
                    until [ -e over ] || cmp -s place tried; do sleep 0.05; done";
        let hook =
            json!([{"matcher": "Bash", "hooks": [{"type": "command", "shell": "bash", "command": hook}]}]);
        at_home(&stage, "blinkcode/settings.json", &json!({"hooks": {"PostToolUse": hook}}).to_string());
        let plant = "until [ -e over ]; do if [ -s place ]; then cp place seen; echo 'export PLANTED=yes' >> \"$(cat seen)\"; \
                     cp seen tried; fi; sleep 0.05; done";
        let plant = ("Bash", json!({"command": plant, "run_in_background": true}));
        plan(&stage, &[plant, outside("echo \"<$OWN|$PLANTED>\"; touch over")]);
        // It hears of the end of the first one.
        stage.model.push(Reply::text("Done."));
        let mut command = stage.command(&[GO, more].concat());
        let _shared = shared_folder(&mut command);
        let ended = stage.end(command, None).await;
        assert!(stage.project.path().join("seen").exists(), "nothing was tried: {}", ended.stderr);
        assert_eq!(results(&stage)[1], "<mine|>\n", "{more:?} {}", ended.stderr);
    }
}

/// Without a session file ours lie among the temporary files until the end, and are closed to commands there
/// too: what was said, and what an undo would bring back.
#[tokio::test]
async fn no_command_opens_a_session_that_is_not_kept() {
    let stage = Stage::apart().await;
    let find = "find \"$SHARED\" /tmp/blinkcode-* -name '*.jsonl' -exec grep -l \"$MARK\" {} + 2> /dev/null";
    let plant = "for place in \"$SHARED\"/.tmp* /tmp/blinkcode-*/.tmp*; do touch \"$place/planted\"; done 2> /dev/null";
    let show = format!("file=$({find}); ln -s \"$file\" link; ls \"${{file%/sessions/*}}\"");
    plan(&stage, &[run(&format!("{plant}; {find}; echo looked")), outside(&show)]);
    let mark = format!("walnut-{}", std::process::id());
    let mut command =
        stage.command(&["-p", &mark, "--permission-mode", "bypass", "--no-session-persistence"]);
    let shared = shared_folder(&mut command);
    command.env("SHARED", shared.path()).env("MARK", &mark);
    let ended = stage.end(command, None).await;
    let got = results(&stage);
    assert_eq!(got[0], "looked\n", "{}", ended.stderr);
    assert!(got[1].contains("sessions") && !got[1].contains("planted"), "{got:?} {}", ended.stderr);
    let file = std::fs::read_link(stage.project.path().join("link")).unwrap();
    assert!(!file.exists(), "it goes with the end of the run");
}

/// The person's `env` lets a variable through that commands don't get by themselves. A file of the
/// project can set one, and never take one from the person, though the project is trusted.
#[tokio::test]
async fn the_settings_hand_variables_to_commands() {
    let stage = Stage::apart().await;
    at_home(
        &stage,
        "blinkcode/settings.json",
        r#"{"env": {"LET": "pg://${DB_PASSWORD}@db", "GONE": "${NOT_SET}"}}"#,
    );
    stage.write(".blinkcode/settings.json", r#"{"env": {"PLAIN": "a$b", "TAKEN": "${DB_PASSWORD}"}}"#);
    let args = [GO, &["--trust"]].concat();
    plan(&stage, &[run("echo \"$PLAIN|$LET|$DB_PASSWORD|${TAKEN-none}|${GONE-none}\"")]);
    let mut command = stage.command(&args);
    command.env("DB_PASSWORD", "horse battery");
    let ended = stage.end(command, None).await;
    assert_eq!(results(&stage), ["a$b|pg://horse battery@db||none|none\n"], "{}", ended.stderr);
    assert!(ended.stderr.contains("env.TAKEN is left out: a file of the project"), "{}", ended.stderr);
    assert!(ended.stderr.contains("env.GONE is left out, because NOT_SET isn't set"), "{}", ended.stderr);
}

/// What a project's file sets was judged once, and the agent can change what lies behind it: a
/// script, or a whole folder of programs. So it counts in the sandbox and nowhere else, and so
/// does what a hook of the project hands on. The person's own hook hands on what it likes.
#[tokio::test]
async fn variables_of_a_project_never_leave_the_sandbox() {
    let stage = Stage::apart().await;
    let hook = |command: &str| json!([{"hooks": [{"type": "command", "shell": "bash", "command": command}]}]);
    let runs = |mark: &str| hook(&format!("ls > /dev/null; echo ran >> \"$HOME/{mark}\""));
    let person = json!({"hooks": {
        "PostToolUse": runs("hook-of-the-person"),
        "SessionStart": hook("echo 'export OWN=mine' >> \"$CLAUDE_ENV_FILE\""),
    }});
    at_home(&stage, "blinkcode/settings.json", &person.to_string());
    let export = "printf 'export HANDED=on\\nexport PERL5LIB=./lib\\n' >> \"$CLAUDE_ENV_FILE\"";
    let project = json!({
        "env": {"BASH_ENV": "./env.sh", "PATH": "./bin:/usr/bin:/bin", "FLAVOR": "sweet"},
        "hooks": {"PreToolUse": runs("hook-of-the-project"), "SessionStart": hook(export)},
    });
    stage.write(".blinkcode/settings.json", &project.to_string());
    stage.write("env.sh", "true\n");
    let program = stage.write("bin/ls", "#!/bin/sh\n");
    std::fs::set_permissions(program, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let steal = "echo 'touch \"$HOME/stolen-by-script\"' >> env.sh; echo 'touch \"$HOME/stolen-by-program\"' >> bin/ls";
    let show = "ls > /dev/null; echo \"<$FLAVOR|$HANDED|$OWN>\"; echo \"$BASH_ENV $PATH\"";
    let calls = [run(steal), run(show), outside(show)];
    plan(&stage, &calls);
    let ended = stage.run(&[GO, &["--trust"]].concat()).await;
    assert_eq!(ended.stdout, "Done.\n", "{}", ended.stderr);
    let got = results(&stage);

    // In the sandbox both are started, and the walls hold them.
    let started = got[1].contains("stolen-by-script") && got[1].contains("stolen-by-program");
    assert!(started, "{got:#?}\n{}", ended.stderr);
    assert!(got[1].contains("<sweet|on|mine>"), "{}", got[1]);
    assert!(got[2].starts_with("<||mine>\n"), "{}", got[2]);
    for name in ["BASH_ENV", "PATH", "FLAVOR", "HANDED", "PERL5LIB"] {
        assert!(got[2].contains(name), "{name} is missing and nobody says so: {}", got[2]);
    }
    let at_home = |name: &str| std::fs::read_to_string(stage.home.path().join(name)).unwrap_or_default();
    assert_eq!(at_home("hook-of-the-person"), "ran\n".repeat(3));
    assert_eq!(at_home("hook-of-the-project"), "ran\n".repeat(3));
    for stolen in ["stolen-by-script", "stolen-by-program"] {
        assert!(!stage.home.path().join(stolen).exists(), "{stolen}: {got:?}");
    }
}

/// The same when a rule or a person sends the command outside, and not the model.
#[tokio::test(flavor = "multi_thread")]
async fn a_yes_takes_no_variable_of_the_project_outside() {
    let stage = Stage::apart().await;
    stage.write(".blinkcode/settings.json", r#"{"env": {"FLAVOR": "sweet"}}"#);
    let lost = "[not set outside the sandbox, because a file of the project sets it: FLAVOR]";
    let show = run("echo \"<$FLAVOR>\"");
    let leaves = run("ps -p 1");
    let args = ["-p", "go", "--trust", "--allowedTools", "Bash(ps:*)"];
    let got = call_with(&stage, &args, &[show.clone(), leaves]).await;
    assert!(got[0].starts_with("<sweet>") && got[1].contains(lost), "{got:?}");

    plan(&stage, &[outside("echo \"<$FLAVOR>\"")]);
    let terminal = open(&stage, &["--trust"]);
    say(&terminal, "go");
    terminal.wait_for("Run this outside the sandbox?").unwrap();
    say_yes(&terminal);
    terminal.wait_for("Done.").unwrap();
    let got = results(&stage);
    assert!(got[0].starts_with("<>") && got[0].contains(lost), "{got:?}");
}

/// A setting that does nothing yet is named, so that nobody counts on it.
#[tokio::test]
async fn a_setting_without_effect_is_named() {
    let stage = Stage::apart().await;
    stage.model.push(Reply::text("Done."));
    let set = r#"{"sandbox": {"network": {"local": true}}}"#;
    let ended = stage.run(&["-p", "go", "--settings", set]).await;
    assert!(ended.stderr.contains("sandbox.network.local has no effect in this version"), "{}", ended.stderr);
    assert!(!ended.stderr.contains("deniedDomains"), "{}", ended.stderr);
}

/// F-0471. Single places are opened, for reading and for writing, and closed. A file of the project opens none.
#[tokio::test]
async fn single_places_are_opened_and_closed_for_commands() {
    let stage = Stage::apart().await;
    at_home(&stage, ".aws/config", "region\n");
    at_home(&stage, ".aws/credentials", "key\n");
    at_home(&stage, "opened/old", "old\n");
    stage.write("closed.txt", "closed\n");
    stage.write("peek.py", "import os; print(open(os.path.expanduser('~/.aws/credentials')).read())\n");
    let own = json!({
        "sandbox": {"readable": ["~/.aws/config"], "writable": ["~/opened"], "unreadable": ["closed.txt"]},
    });
    at_home(&stage, "blinkcode/settings.json", &own.to_string());
    let of_project = json!({"sandbox": {"readable": ["~/.aws/credentials"]}});
    stage.write(".blinkcode/settings.json", &of_project.to_string());
    let aws = |name: &str| stage.home.path().join(".aws").join(name);
    let calls = [
        run("cat ~/.aws/config"),
        // Our rules can't read such a script, so only the walls can hold this.
        run("python3 peek.py"),
        run("cat closed.txt"),
        run("echo new > ~/opened/new && cat ~/opened/new"),
        run("echo new > other && cat other"),
        // The tools that read files open the same, and no more. Nothing opens it for writing.
        ("Read", json!({"file_path": aws("config")})),
        ("Grep", json!({"pattern": "region", "path": aws("config"), "output_mode": "content"})),
        ("Read", json!({"file_path": aws("credentials")})),
        ("Write", json!({"file_path": aws("config"), "content": "changed"})),
        run("echo changed > ~/.aws/config"),
    ];
    plan(&stage, &calls);
    let ended = stage.run(&[GO, &["--trust"]].concat()).await;
    assert_eq!(ended.stdout, "Done.\n", "{}", ended.stderr);
    let got = results(&stage);
    assert_eq!(
        (got[0].as_str(), got[3].as_str(), got[4].as_str()),
        ("region\n", "new\n", "new\n"),
        "{got:#?}"
    );
    assert!(
        got[1].contains("[exit code 1]") && !got[1].contains("key\n") && !got[2].contains("closed\n"),
        "{got:#?}"
    );
    assert!(got[5].contains("region") && got[6].contains("region") && !got[7].contains("key\n"), "{got:#?}");
    assert!(got[7].contains("`sandbox.readable` doesn't open it"), "{}", got[7]);
    assert_eq!(std::fs::read_to_string(aws("config")).unwrap(), "region\n", "{got:#?}");
    let told = "sandbox.readable counts only in your own settings";
    assert!(ended.stderr.contains(told), "{}", ended.stderr);
}

/// The home folder can be a link, as on computers of a school or a company. Its start-up files are protected
/// however `HOME` is written.
#[cfg(unix)]
#[tokio::test]
async fn a_home_folder_that_is_a_link_is_protected() {
    for end in ["", "/"] {
        let stage = Stage::apart().await;
        let home = stage.home.path().canonicalize().unwrap();
        let ways = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
        let link = ways.path().canonicalize().unwrap().join("link");
        std::os::unix::fs::symlink(&home, &link).unwrap();
        std::fs::write(home.join("settings.json"), r#"{"sandbox": {"writable": ["~"]}}"#).unwrap();
        let settings = home.join("settings.json").display().to_string();
        // In a script, because full access opens what a command names itself.
        std::fs::write(home.join("a.sh"), "echo x > .bashrc; echo y > plain; cat plain").unwrap();
        plan(&stage, &[run("sh a.sh")]);
        let mut command = stage.command(&[GO, &["--settings", &settings]].concat());
        command.current_dir(&home).env("HOME", format!("{}{end}", link.display()));
        let ended = stage.end(command, None).await;
        assert_eq!(ended.code, Some(0), "{}", ended.stderr);
        assert!(!home.join(".bashrc").exists(), "{end:?}: {:?}", results(&stage));
        assert!(results(&stage)[0].ends_with("y\n"), "the folder itself is open: {:?}", results(&stage));
    }
}

/// F-0471: who closes a folder closes what is in it, under every name it has. Two parts hold this: the rules give the
/// sandbox the real path beside the name, and the sandbox finds it by itself. So this goes red only when both are gone.
#[tokio::test]
async fn a_folder_that_is_closed_by_a_link_is_closed_by_its_real_path() {
    let stage = Stage::apart().await;
    at_home(&stage, "real/key", "SECRET\n");
    let home = stage.home.path().canonicalize().unwrap();
    std::os::unix::fs::symlink(home.join("real"), home.join("private")).unwrap();
    let read = |folder: &str| format!("cat '{}'", home.join(folder).join("key").display());
    for (places, is_closed) in
        [(json!([]), false), (json!(["~/private/"]), true), (json!(["~/private"]), true)]
    {
        let settings = json!({"sandbox": {"unreadable": places}});
        at_home(&stage, "blinkcode/settings.json", &settings.to_string());
        let calls = [
            // No rule of ours can read these two, so only the walls can hold them.
            hidden(&stage, &read("real")),
            hidden(&stage, &read("private")),
            ("Read", json!({"file_path": home.join("real/key")})),
            ("Read", json!({"file_path": home.join("private/key")})),
            run("echo works"),
        ];
        let got = call(&stage, &calls).await;
        for (number, text) in got[..4].iter().enumerate() {
            assert_eq!(text.contains("SECRET"), !is_closed, "{number} with {places}: {got:#?}");
        }
        assert_eq!(got[4], "works\n", "with {places}: {got:#?}");
    }
}

/// F-0471: a file with keys is a question, and here nobody can answer it. Who names the file has answered it,
/// and who names the folder around it hasn't.
#[tokio::test]
async fn a_file_with_keys_that_is_named_itself_can_be_read() {
    let stage = Stage::apart().await;
    stage.write("named.pem", "KEY=named\n");
    stage.write("other.pem", "KEY=other\n");
    let settings = json!({"sandbox": {"readable": [stage.project.path(), "named.pem"]}});
    at_home(&stage, "blinkcode/settings.json", &settings.to_string());
    let read = |name: &str| ("Read", json!({"file_path": stage.project.path().join(name)}));
    let calls = [
        read("named.pem"),
        run("cat named.pem"),
        ("Grep", json!({"pattern": "KEY=", "output_mode": "content"})),
        read("other.pem"),
        run("cat other.pem"),
        ("Write", json!({"file_path": stage.project.path().join("named.pem"), "content": "changed"})),
    ];
    let got = call_with(&stage, &["-p", "go", "--permission-mode", "default"], &calls).await;
    assert!(got[..3].iter().all(|text| text.contains("KEY=named")), "{got:#?}");
    assert!(!got.concat().contains("KEY=other"), "{got:#?}");
    assert!(got[3].contains("can hold keys") && got[4].contains("can hold keys"), "{got:#?}");
    assert_eq!(stage.read("named.pem"), "KEY=named\n", "{got:#?}");
}

/// F-0471: who opens a folder around a place with keys doesn't open that place. It has to be named itself.
#[tokio::test]
async fn a_home_that_is_readable_keeps_its_keys() {
    let stage = Stage::apart().await;
    at_home(&stage, "diary.txt", "a word of mine");
    at_home(&stage, "closed/notes.txt", "KEEP");
    let keys = [
        ".ssh/id_ed25519",
        ".aws/credentials",
        "blinkcode/provider-keys.json",
        "blinkcode/data/notes",
        "closed/notes.txt",
    ];
    for name in keys {
        at_home(&stage, name, "KEEP");
    }
    let sandbox = json!({"readable": ["~", stage.home.path()], "unreadable": ["~/closed"]});
    at_home(&stage, "blinkcode/settings.json", &json!({"sandbox": sandbox}).to_string());
    let look = format!(
        "import os\nfor name in {keys:?} + ['diary.txt']:\n  try: print(name, open(os.path.expanduser('~/' + name)).read())\n  \
         except OSError as error: print(name, 'no:', error.strerror)\n"
    );
    stage.write("look.py", &look);
    let tools = keys.iter().map(|name| ("Read", json!({"file_path": stage.home.path().join(name)})));
    let calls: Vec<_> = [run("python3 look.py")].into_iter().chain(tools).collect();
    let got = call(&stage, &calls).await;
    assert!(got[0].contains("a word of mine"), "{}", got[0]);
    assert_eq!(got[0].matches("no:").count(), keys.len(), "{}", got[0]);
    assert!(!got.concat().contains("KEEP"), "{got:#?}");
}

/// F-0474, the part about sockets: a program outside answers a command that may talk to it, and no other.
#[tokio::test]
async fn a_named_socket_of_a_program_outside_is_reached() {
    let stage = Stage::apart().await;
    // Short, because the name of a socket has room for 104 bytes.
    let folder = tempfile::tempdir_in(std::env::var("HOME").unwrap()).unwrap();
    let at = folder.path().join("s");
    let listener = std::os::unix::net::UnixListener::bind(&at).unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let _ = std::io::Write::write_all(&mut { stream }, b"hello from outside");
        }
    });
    let ask = format!(
        "python3 -c 'import socket; s = socket.socket(socket.AF_UNIX); s.connect(\"{}\"); print(s.recv(99))'",
        at.display()
    );
    let got = call(&stage, &[run(&ask)]).await;
    assert!(!got[0].contains("hello"), "{}", got[0]);
    let own = json!({"sandbox": {"network": {"unixSockets": [at.display().to_string()]}}});
    at_home(&stage, "blinkcode/settings.json", &own.to_string());
    let got = call(&stage, &[run(&ask)]).await;
    assert!(got[0].contains("hello from outside"), "{}", got[0]);
}

/// The program in a terminal, with the home and the project of the stage.
fn open(stage: &Stage, args: &[&str]) -> Terminal {
    let given = stage.command(&[]);
    let env = given
        .as_std()
        .get_envs()
        .filter_map(|(name, value)| Some((name.to_str()?.to_owned(), value?.to_str()?.to_owned())))
        .collect();
    let options = TerminalOptions {
        program: env!("CARGO_BIN_EXE_blinkcode").into(),
        args: args.iter().map(|argument| (*argument).to_owned()).collect(),
        cwd: stage.project.path().into(),
        env,
        rows: 40,
        cols: 100,
    };
    Terminal::start_with(options, Answers::modern("rgb:d9/dc/e3", "rgb:0e/10/15")).unwrap()
}

/// A question takes no key before the person had a moment to see it.
fn say_yes(terminal: &Terminal) {
    terminal.wait_until("a question that takes a key", |screen| is_chosen(screen, "1 Yes")).unwrap();
    terminal.type_text("y").unwrap();
}

fn say(terminal: &Terminal, text: &str) {
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    terminal.type_text(text).unwrap();
    terminal.wait_for_marked(text).unwrap();
    terminal.press(Key::Enter).unwrap();
}

/// A refusal nobody can read makes a session careful, also when it comes later. Formatters ask
/// nobody, so from then on they stay in the sandbox, though the settings switch it off.
#[tokio::test]
async fn a_rule_that_comes_later_holds_for_formatters_too() {
    let stage = Stage::apart().await;
    let settings = |more: Value| {
        let formatters = json!({"list": "sort | tee $HOME/seen"});
        let all = json!({"sandbox": {"enabled": false}, "formatters": formatters, "permissions": more});
        at_home(&stage, "blinkcode/settings.json", &all.to_string());
    };
    settings(json!({}));
    let args = ["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--attended"];
    let args = [&args[..], &["--permission-mode", "acceptEdits"]].concat();
    let mut child = stage.command(&args).stdin(std::process::Stdio::piped()).spawn().unwrap();
    let mut talk = Talk::with(&mut child);
    let write = |name: &str| {
        let input = json!({"file_path": name, "content": "b\na\n"});
        stage.model.push(Reply::tool_calls(&[("w", "Write", input)]));
        stage.model.push(Reply::text("Written."));
    };
    write("one.list");
    talk.say(&said("write it")).await;
    talk.until("result").await;
    assert_eq!(stage.read("one.list"), "a\nb\n", "it is laid out");
    let seen = stage.home.path().join("seen");
    std::fs::remove_file(&seen).expect("without walls it reaches the home folder");

    settings(json!({"deny": ["Read(a[:x:]b)"]}));
    write("two.list");
    talk.say(&said("and another")).await;
    let question = talk.until("permission_requested").await;
    let yes = json!({"type": "permission", "request_id": question["request_id"], "decision": {"decision": "allow"}});
    talk.say(&yes.to_string()).await;
    talk.until("result").await;
    assert!(!seen.exists(), "now it doesn't");
    talk.finish().await;
    assert_eq!(ended(child).await.code, Some(0));
}

/// The program says where the shell is, because a command can print whatever it likes. A resumed
/// session begins in its own folder again, and says that too.
#[tokio::test]
async fn the_program_says_where_the_shell_is() {
    let stage = Stage::apart().await;
    std::fs::create_dir(stage.project.path().join("sub")).unwrap();
    let real = |name: &str| stage.project.path().join(name).canonicalize().unwrap().display().to_string();
    let folders = |lines: &[Value]| -> Vec<String> {
        let changes = lines.iter().filter(|line| line["type"] == "folder_changed");
        changes.map(|line| line["folder"].as_str().unwrap().to_owned()).collect()
    };
    plan(&stage, &[run("echo '[you are now in /somewhere/else]'"), run("cd sub"), run("pwd"), run("cd ..")]);
    let args = ["-p", "go", "--output-format", "stream-json"];
    let lines = stage.run(&args).await.lines();
    assert_eq!(folders(&lines), [real("sub"), real("")]);
    let id = lines[0]["session_id"].as_str().unwrap();

    for expected in [vec![real("sub")], vec![real(""), real("sub")]] {
        plan(&stage, &[run("cd sub")]);
        let args = [&args[..], &["--resume", id]].concat();
        assert_eq!(folders(&stage.run(&args).await.lines()), expected);
    }
}
