//! Settings do what they say, in the real program.
#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "a test that can't start its program should fail")]

mod support;

use blinkcode_testkit::{Key, Reply};
use serde_json::{Value, json};
use support::{person::*, *};

fn set(stage: &Stage, settings: &Value) {
    let folder = stage.home.path().join("blinkcode");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("settings.json"), settings.to_string()).unwrap();
}

fn git(stage: &Stage, arguments: &[&str]) {
    let mut git = std::process::Command::new("git");
    git.args(["-c", "user.name=A", "-c", "user.email=a@example.com"]).args(arguments);
    git.current_dir(stage.project.path()).env("GIT_CONFIG_GLOBAL", "/dev/null");
    assert!(git.output().unwrap().status.success());
}

/// `screen.screenReader` starts as `--plain` does, and `--inline` is a word for a screen all the same.
#[tokio::test(flavor = "multi_thread")]
async fn somebody_who_hears_the_screen_gets_plain_lines() {
    let stage = Stage::new([]).await;
    set(&stage, &json!({"screen": {"screenReader": true}}));
    let terminal = open(&stage, ASKS, &[]);
    terminal.wait_for("/help lists the commands").unwrap();
    drop(terminal);
    open(&stage, &["--inline"], &[]).wait_for("/ commands").unwrap();
}

/// `screen.terminalTitle` off leaves the window its name, and `screen.respectGitignore` off shows what
/// Git ignores in the list behind `@`.
#[tokio::test(flavor = "multi_thread")]
async fn the_window_keeps_its_name_and_ignored_files_are_offered() {
    for is_usual in [true, false] {
        let stage = Stage::apart().await;
        stage.write(".gitignore", "secret-plans.txt\n");
        stage.write("secret-plans.txt", "x");
        stage.write("open-plans.txt", "x");
        if !is_usual {
            set(&stage, &json!({"screen": {"terminalTitle": false, "respectGitignore": false}}));
        }
        let terminal = open(&stage, ASKS, &[]);
        terminal.wait_for("Ask first").unwrap();
        terminal.type_text("@plans").unwrap();
        let screen = terminal.wait_for("open-plans.txt").unwrap();
        let screen = if is_usual { screen } else { terminal.wait_for("secret-plans.txt").unwrap() };
        assert_eq!(screen.contains("secret-plans.txt"), !is_usual, "{screen}");
        let raw = terminal.raw_output();
        let is_named = raw.windows(4).any(|bytes| bytes == b"\x1b]2;");
        assert_eq!(is_named, is_usual);
        terminal.press(Key::Escape).unwrap();
    }
}

/// Somebody would wonder why the agent never asks, so the first start with the setting says it.
#[tokio::test(flavor = "multi_thread")]
async fn a_start_says_once_that_nothing_is_asked() {
    let stage = Stage::apart().await;
    set(&stage, &json!({"permissions": {"denyInsteadOfPrompting": true}}));
    for is_first in [true, false] {
        let terminal = open(&stage, ASKS, &[]);
        let screen = terminal.wait_for("Ask first").unwrap();
        let screen = if is_first { terminal.wait_for("can't ask you anything").unwrap() } else { screen };
        assert_eq!(screen.contains("denyInsteadOfPrompting"), is_first, "{screen}");
    }
}

/// `gitInstructions` off: the model knows the state of the repository, and nothing about how to commit.
#[tokio::test]
async fn the_words_about_commits_can_be_left_out() {
    for is_usual in [true, false] {
        let stage = Stage::apart().await;
        stage.model.push(Reply::text("Hi."));
        stage.write("a.txt", "x");
        git(&stage, &["add", "a.txt"]);
        git(&stage, &["commit", "-q", "-m", "begin with a file"]);
        if !is_usual {
            set(&stage, &json!({"gitInstructions": false}));
        }
        let ended = stage.run(&["-p", "hi"]).await;
        assert_eq!((ended.code, ended.stderr.as_str()), (Some(0), ""));
        let told = last_text(&stage.asked()[0]);
        assert!(told.contains("Git: "), "{told}");
        assert_eq!(told.contains("Latest commits"), is_usual, "{told}");
        assert_eq!(told.contains("End the commit messages"), is_usual, "{told}");
    }
}

/// `commands.timeoutMs`: a command that takes longer goes on in the background, and the model knows the
/// time.
#[tokio::test]
async fn commands_have_the_time_that_was_set() {
    let stage = Stage::apart().await;
    set(&stage, &json!({"commands": {"timeoutMs": 1000}}));
    let slow = json!({"command": "echo early; until [ -e go ]; do sleep 0.1; done"});
    stage.model.push(Reply::tool_calls(&[("a", "Bash", slow)]));
    stage.model.push(Reply::text("Done."));
    // The agent may hear of the end of its command before the run is over, and answers that too.
    stage.model.push(Reply::text("It has ended."));
    let go = async {
        stage.until_asked(2).await;
        stage.write("go", "");
    };
    let (ended, ()) = tokio::join!(stage.run(&["-p", "go", "--dangerously-skip-permissions"]), go);
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    let asked = stage.asked();
    assert!(asked[0]["tools"].to_string().contains("default 1000"), "{}", asked[0]["tools"]);
    assert!(asked[1].to_string().contains("background"), "{}", asked[1]);
}

/// `commands.shell`: what a person types after `!` runs there, and `cd` still lasts. A shell of another
/// language isn't used, and that is said.
#[tokio::test(flavor = "multi_thread")]
async fn a_command_of_the_person_runs_in_their_shell() {
    let stage = Stage::apart().await;
    // It says that it was here, and does the rest as usual.
    let shell = stage.home.path().join("bin").join("zsh");
    std::fs::create_dir_all(shell.parent().unwrap()).unwrap();
    std::fs::write(&shell, "#!/bin/sh\necho \"it's mine\"\nexec /bin/sh \"$@\"\n").unwrap();
    let mode = std::os::unix::fs::PermissionsExt::from_mode(0o755);
    std::fs::set_permissions(&shell, mode).unwrap();
    set(&stage, &json!({"commands": {"shell": shell}}));
    stage.write("inside/there.txt", "x");
    let terminal = open(&stage, ASKS, &[]);
    terminal.wait_for("Ask first").unwrap();
    terminal.type_text("!cd inside && echo \"a 'b' $((1 + 2))\"").unwrap();
    // Enter right behind it would be part of a paste.
    terminal.wait_for("$((1 + 2))").unwrap();
    terminal.press(Key::Enter).unwrap();
    let screen = terminal.wait_for("a 'b' 3").unwrap();
    assert!(screen.contains("it's mine"), "{screen}");
    terminal.type_text("!ls").unwrap();
    terminal
        .wait_until("the command", |screen| screen.lines().any(|row| row.trim().ends_with(" ls")))
        .unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("there.txt").unwrap();
    drop(terminal);

    set(&stage, &json!({"commands": {"shell": "/usr/bin/fish"}}));
    stage.model.push(Reply::text("Hi."));
    let ended = stage.run(&["-p", "hi"]).await;
    assert!(ended.stderr.contains("`commands.shell` can't be `/usr/bin/fish`"), "{}", ended.stderr);
}

/// One that does nothing yet is a note, and only the one people rely on has a line of its own.
#[tokio::test(flavor = "multi_thread")]
async fn a_setting_without_effect_says_so() {
    let stage = Stage::new([]).await;
    set(
        &stage,
        &json!({"screen": {"editorMode": "normal"}, "language": "de", "telemetry": {"endpoint": "https://a.example"},
            "sessions": {"keepDays": 30}, "plansDirectory": "plans"}),
    );
    let terminal = open(&stage, ASKS, &[]);
    let screen = terminal.wait_for("3 things to check in your setup · /doctor").unwrap();
    assert!(screen.contains("sessions.keepDays"), "{screen}");
    assert!(!screen.contains("telemetry") && !screen.contains("language"), "{screen}");
    say(&terminal, "/doctor");
    terminal.wait_for("sends no records to anybody").unwrap();
    let screen = terminal.wait_for("language has no effect in this version").unwrap();
    assert!(!screen.contains('`'), "{screen}");
    assert!(!screen.contains("editorMode") && screen.contains("plansDirectory"), "{screen}");
}
