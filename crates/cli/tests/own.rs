//! Commands the person runs themselves with `!`, in the real program and with a real shell.

#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "a test that can't start its program should fail")]

mod support;

use std::time::Duration;

use blinkcode_testkit::{
    Key, Reply, Terminal,
    look::{Marks as _, has_begun, is_idle},
};
use serde_json::json;
use support::{person::*, *};

fn begin(stage: &Stage) -> Terminal {
    let terminal = open(stage, ASKS, &[]);
    terminal.wait_until("the session to begin", has_begun).unwrap();
    terminal
}

/// Turn the prompt into a command line, and write a command. It isn't run yet.
fn write(terminal: &Terminal, command: &str) {
    terminal.type_text("!").unwrap();
    terminal.wait_for("Run a command outside the sandbox").unwrap();
    // All of it, or Enter is a part of what is still coming. The same words can stand in the conversation already,
    // and a long command goes over several rows.
    let close = |text: &str| text.split_whitespace().collect::<String>();
    let whole = close(command);
    let count = |screen: &str| close(screen).matches(&whole).count();
    let before = count(&terminal.screen());
    terminal.type_text(command).unwrap();
    terminal.wait_until("the whole command", |screen| count(screen) > before).unwrap();
}

fn run(terminal: &Terminal, command: &str) {
    write(terminal, command);
    terminal.press(Key::Enter).unwrap();
}

/// F-0587: it runs at once, without a question and outside the sandbox, what it prints is seen
/// while it still runs, and the next request has the command and its output.
#[tokio::test(flavor = "multi_thread")]
async fn a_command_of_the_person_runs_and_the_agent_knows() {
    let stage = Stage::new([Reply::text("I see it.")]).await;
    let terminal = begin(&stage);
    let outside = tempfile::tempdir().unwrap();
    let (file, go) = (outside.path().join("made"), outside.path().join("go"));
    let command =
        "echo early; until [ -e $GO ]; do sleep 0.02; done; echo it is $((40 + 2)) >$MADE; cat $MADE; exit 3";
    let command = command.replace("$GO", go.to_str().unwrap()).replace("$MADE", file.to_str().unwrap());
    terminal.resize(40, 200).unwrap();
    run(&terminal, &command);
    terminal.wait_until("its first line", |screen| screen.lines().any(|row| row.trim() == "early")).unwrap();
    terminal.wait_for("esc stop").unwrap();
    std::fs::write(&go, "").unwrap();
    terminal.wait_for("it is 42").unwrap();
    terminal.wait_for("exit 3").unwrap();
    assert!(file.exists(), "it writes where the sandbox wouldn't");
    assert!(stage.asked().is_empty(), "no model was asked");

    say(&terminal, "what was that?");
    terminal.wait_for("I see it.").unwrap();
    let request = stage.asked()[0]["messages"].to_string();
    for part in ["echo early", "it is 42", "exit code 3", "what was that?"] {
        assert!(request.contains(part), "{part} is missing: {request}");
    }
    let screen = terminal.screen();
    assert!(!screen.contains("own-command"), "the words for the model aren't shown\n{screen}");
    assert_eq!(leave(terminal), 0);
}

/// It runs as in the person's own terminal, with the tools that the project has in their `PATH`.
#[tokio::test(flavor = "multi_thread")]
async fn a_command_of_the_person_finds_the_tools_of_the_project() {
    let stage = Stage::new([]).await;
    let tool = stage.write("bin/tool-of-the-project", "#!/bin/sh\necho found by $((40 + 2))\n");
    std::fs::set_permissions(tool, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let path = format!("{}:{}", stage.project.path().join("bin").display(), std::env::var("PATH").unwrap());
    let terminal = open(&stage, ASKS, &[("PATH", &path)]);
    terminal.wait_until("the session to begin", has_begun).unwrap();
    run(&terminal, "tool-of-the-project");
    terminal.wait_for("found by 42").unwrap();
    assert_eq!(leave(terminal), 0);
}

/// Its middle is only in a file. What isn't shown is counted all the same, now and when the session goes on.
#[tokio::test(flavor = "multi_thread")]
async fn a_very_long_output_says_how_much_there_is() {
    let stage = Stage::new([]).await;
    let terminal = begin(&stage);
    run(&terminal, "seq 1 20000");
    let screen = terminal.wait_for("19984 more lines").unwrap();
    assert!(screen.contains("19990") && !screen.contains("19989\n"), "{screen}");
    all_of_it_is_on_the_page(&terminal);
    drop(terminal);
    let terminal = open(&stage, &["--continue"], &[]);
    terminal.wait_for("19984 more lines").unwrap();
    all_of_it_is_on_the_page(&terminal);

    // The file is gone. The page says at the place how much is missing, and the row promises less from then on.
    for file in saved_outputs(&stage) {
        std::fs::remove_file(file).unwrap();
    }
    terminal.press(Key::Ctrl('o')).unwrap();
    terminal.wait_for("esc back").unwrap();
    terminal.type_text("/missing here").unwrap();
    let screen = terminal.wait_for("1 of 1").unwrap();
    assert!(screen.contains("lines are missing here") && screen.contains("is gone"), "{screen}");
    leave_the_search(&terminal);
    close_the_page(&terminal);
    let screen = terminal.wait_for("19984 more lines").unwrap();
    assert!(!screen.contains("to read them") && screen.contains("ctrl+o"), "{screen}");
}

/// 4S1: a session that goes on knows a long output for what it is. Its words for the model stood there as a prompt.
#[tokio::test(flavor = "multi_thread")]
async fn words_for_the_model_never_come_back_as_a_prompt() {
    let stage = Stage::new([Reply::text("Hello.")]).await;
    let terminal = begin(&stage);
    say(&terminal, "a prompt");
    terminal.wait_for("Hello.").unwrap();
    turn_ends(&terminal);
    run(&terminal, "seq 1 20000");
    terminal.wait_for("19984 more lines").unwrap();
    assert_eq!(leave(terminal), 0);

    let terminal = open(&stage, &["--continue"], &[]);
    let screen = terminal.wait_for("19984 more lines").unwrap();
    assert!(!screen.contains("no order"), "words for the model\n{screen}");
    terminal.press(Key::Escape).unwrap();
    terminal.wait_for("esc again return").unwrap();
    terminal.press(Key::Escape).unwrap();
    let screen = terminal.wait_for("Go back to before a prompt").unwrap();
    assert!(!screen.contains("own-command"), "nobody wrote that\n{screen}");
    terminal.press(Key::Escape).unwrap();
}

/// Line 10,000 of `seq 1 20000` is in the file only.
fn all_of_it_is_on_the_page(terminal: &Terminal) {
    let screen = terminal.screen();
    assert!(screen.contains("ctrl+o to read them"), "{screen}");
    terminal.press(Key::Ctrl('o')).unwrap();
    terminal.wait_for("esc back").unwrap();
    terminal.type_text("/10000").unwrap();
    let screen = terminal.wait_for("1 of 1").unwrap();
    assert!(screen.contains("9999") && screen.contains("10001"), "{screen}");
    leave_the_search(terminal);
    close_the_page(terminal);
}

fn leave_the_search(terminal: &Terminal) {
    terminal.press(Key::Escape).unwrap();
    terminal.wait_for("esc back").unwrap();
}

fn saved_outputs(stage: &Stage) -> Vec<std::path::PathBuf> {
    let mut folders = vec![stage.home.path().to_owned()];
    let mut found = Vec::new();
    while let Some(folder) = folders.pop() {
        for path in std::fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().path()) {
            match path.is_dir() {
                true => folders.push(path),
                false if path.parent().unwrap().ends_with("commands") => found.push(path),
                false => {}
            }
        }
    }
    assert!(!found.is_empty());
    found
}

/// What the person stopped is stopped, whoever began it, and nothing about it is red.
#[tokio::test(flavor = "multi_thread")]
async fn what_the_person_stops_is_stopped_and_not_failed() {
    let run = json!({"command": "echo early; sleep 60"});
    let stage = Stage::new([Reply::tool_calls(&[("c", "Bash", run)])]).await;
    let terminal = open(&stage, &["--permission-mode", "bypassPermissions"], &[]);
    terminal.wait_until("the session to begin", has_begun).unwrap();
    say(&terminal, "run it");
    terminal.wait_for("Working").unwrap();
    terminal.press(Key::Escape).unwrap();
    let screen = terminal.wait_for("Stopped after").unwrap();
    let row = |screen: &str| screen.lines().find(|row| row.contains("Run ")).unwrap_or_default().to_owned();
    assert!(row(&screen).contains("stopped after") && !screen.contains("failed"), "{screen}");
    drop(terminal);
    let terminal = open(&stage, &["--continue"], &[]);
    let screen = terminal.wait_for("Stopped after").unwrap();
    assert!(row(&screen).contains("stopped after") && !screen.contains("failed"), "{screen}");
}

/// After `!` the page of a call counts it at once, and after `/clear` it knows nothing of the session before.
#[tokio::test(flavor = "multi_thread")]
async fn a_new_session_counts_its_own_calls() {
    let stage = Stage::new([]).await;
    let terminal = begin(&stage);
    let runs = |words: &str| {
        // More than fits under its row, so ctrl+o opens its page.
        run(&terminal, &format!("seq 1 40 | sed 's/^/{words} /'"));
        terminal.wait_for(&format!("{words} 40")).unwrap();
        terminal.wait_until("nothing to stop", |screen| !screen.contains("esc stop")).unwrap();
    };
    let page = |shows: &str| {
        terminal.press(Key::Ctrl('o')).unwrap();
        let screen = terminal.wait_for(shows).unwrap();
        terminal.press(Key::Escape).unwrap();
        terminal.wait_until("the prompt again", is_idle).unwrap();
        screen
    };
    runs("one apple");
    runs("two pears");
    page("2 of 2");
    runs("three plums");
    page("3 of 3");
    say(&terminal, "/clear");
    terminal.wait_until("a new session", |screen| !screen.contains("plums") && has_begun(screen)).unwrap();
    runs("four figs");
    let screen = page("four figs 1\n");
    assert!(!screen.contains(" of ") && !screen.contains("l list"), "{screen}");
    runs("five dates");
    page("2 of 2");
    terminal.press(Key::Ctrl('o')).unwrap();
    terminal.wait_for("l list").unwrap();
    terminal.type_text("l").unwrap();
    let list = terminal.wait_for("enter open").unwrap();
    assert!(list.contains("four figs") && list.contains("five dates") && !list.contains("plums"), "{list}");
}

/// A session with nothing but a command is a session: the way out names it, `--continue` opens it, and
/// `/resume` has it.
#[tokio::test(flavor = "multi_thread")]
async fn a_session_begins_with_the_first_command() {
    let stage = Stage::new([]).await;
    let terminal = begin(&stage);
    run(&terminal, "echo $((40 + 2)) apples");
    terminal.wait_for("42 apples").unwrap();
    terminal.wait_until("nothing to stop", |screen| !screen.contains("esc stop")).unwrap();
    terminal.press(Key::Ctrl('c')).unwrap();
    terminal.wait_for("ctrl+c again leaves").unwrap();
    terminal.press(Key::Ctrl('c')).unwrap();
    terminal.wait_for("To go on: blinkcode --resume").unwrap();

    // Nobody has told the model yet, so it reads that with the first prompt, once.
    let terminal = open(&stage, &["--continue"], &[]);
    terminal.wait_for("42 apples").unwrap();
    stage.model.push(Reply::text("I see apples."));
    say(&terminal, "what was that?");
    terminal.wait_for("I see apples.").unwrap();
    let request = stage.asked().remove(0)["messages"].to_string();
    assert_eq!(request.matches("<own-command>").count(), 1, "{request}");
    assert!(request.contains("42 apples") && request.contains("what was that?"), "{request}");
    assert_eq!(leave(terminal), 0);
    let terminal = begin(&stage);
    terminal.type_text("/resume ").unwrap();
    let screen = terminal.wait_for("just now").unwrap();
    assert!(screen.marks("what was that?"), "{screen}");
}

/// The person edits a file with `!` while a command of the agent runs, in the same terminal. Undo takes back
/// neither without asking.
#[tokio::test(flavor = "multi_thread")]
async fn undo_leaves_alone_what_the_person_ran_beside_the_agent() {
    let wait = "until [ -e go ]; do sleep 0.02; done; echo two > agent.txt";
    let stage =
        Stage::new([Reply::tool_calls(&[("b", "Bash", json!({"command": wait}))]), Reply::text("Done.")])
            .await;
    stage.write("notes.txt", "mine\n");
    let terminal = open(&stage, &["--permission-mode", "bypass"], &[]);
    terminal.wait_until("the session to begin", has_begun).unwrap();
    say(&terminal, "work");
    terminal.wait_for("Run         until").unwrap();
    // The hint of an own command has no place while a turn runs.
    terminal.type_text("!echo more >> notes.txt; touch go").unwrap();
    terminal.wait_for("touch go").unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("Done.").unwrap();
    terminal.wait_until("the turn to end", |screen| !screen.contains("esc stop")).unwrap();
    say(&terminal, "/undo");
    let screen = terminal.wait_for("Leave everything as it is").unwrap();
    let is_kept = |name: &str| screen.lines().any(|row| row.contains("Keep") && row.contains(name));
    assert!(is_kept("notes.txt") && is_kept("agent.txt") && screen.contains("maybe by you"), "{screen}");
    assert_eq!(stage.read("notes.txt"), "mine\nmore\n");
}

/// Nobody waits longer than the settings say, and the command goes on. Undo knows what it writes then.
#[tokio::test(flavor = "multi_thread")]
async fn undo_knows_what_a_command_writes_after_its_time() {
    let wait = "echo early > early.txt; until [ -e go ]; do sleep 0.02; done; rm go; echo late > late.txt";
    let stage = Stage::new([
        Reply::tool_calls(&[("b", "Bash", json!({"command": wait}))]),
        Reply::text("It takes a while."),
        Reply::text("Now it is done."),
    ])
    .await;
    let settings = json!({"commands": {"timeoutMs": 1000}}).to_string();
    let args = ["--permission-mode", "bypass", "--settings", &settings];
    let terminal = open(&stage, &args, &[]);
    terminal.wait_until("the session to begin", has_begun).unwrap();
    say(&terminal, "work");
    terminal.wait_for("It takes a while.").unwrap();
    std::fs::write(stage.project.path().join("go"), "").unwrap();
    terminal.wait_for("Now it is done.").unwrap();
    terminal.wait_until("the turn to end", |screen| !screen.contains("esc stop")).unwrap();
    say(&terminal, "/undo");
    let screen = terminal.wait_for("Leave everything as it is").unwrap();
    let is_there =
        |verb: &str, name: &str| screen.lines().any(|row| row.contains(verb) && row.contains(name));
    assert!(is_there("Remove", "early.txt") && is_there("Keep", "late.txt"), "{screen}");
}

/// F-0587: a sign of its own, only commands before it, and the way back.
#[tokio::test(flavor = "multi_thread")]
async fn the_prompt_becomes_a_command_line_and_a_prompt_again() {
    let stage = Stage::new([Reply::text("Hello.")]).await;
    let terminal = begin(&stage);
    say(&terminal, "a prompt");
    terminal.wait_for("Hello.").unwrap();
    terminal.wait_until("the turn to end", |screen| !screen.contains("esc stop")).unwrap();
    run(&terminal, "echo one");
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    terminal.type_text("!").unwrap();
    terminal.wait_for("Run a command outside the sandbox").unwrap();
    terminal.press(Key::Up).unwrap();
    // Not the prompt, though it was never sent to a shell.
    terminal.wait_until("the last command", |screen| last_line(screen, "! echo one")).unwrap();
    terminal.press(Key::Up).unwrap();
    terminal.press(Key::Down).unwrap();
    terminal.wait_for("Run a command outside the sandbox").unwrap();
    terminal.press(Key::Backspace).unwrap();
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    // Here both come back, each as what it was.
    terminal.press(Key::Up).unwrap();
    terminal.wait_until("the last command", |screen| last_line(screen, "! echo one")).unwrap();
    terminal.press(Key::Up).unwrap();
    terminal.wait_until("the last prompt", |screen| last_line(screen, "› a prompt")).unwrap();
    // The session had begun, so what the command printed went to the model by itself.
    assert!(!terminal.screen().contains("own-command"), "words for the model\n{}", terminal.screen());
}

/// The prompt itself, below everything that was said.
fn last_line(screen: &str, text: &str) -> bool {
    let is_prompt = |row: &&str| row.trim_start().starts_with(['!', '›']);
    screen.lines().rev().find(is_prompt).is_some_and(|row| row.split_whitespace().eq(text.split(' ')))
}

/// F-0587: Esc stops it with everything it started, also while the agent works, which goes on.
#[tokio::test(flavor = "multi_thread")]
async fn esc_stops_the_command_and_not_the_turn() {
    let slow = Reply::text(&"word ".repeat(150)).with_pause(Duration::from_millis(40));
    let stage = Stage::new([slow]).await;
    let terminal = begin(&stage);
    say(&terminal, "go");
    terminal.wait_for("word word").unwrap();
    run(&terminal, "echo begun; sleep 1000");
    terminal.wait_for("Running     echo begun").unwrap();
    terminal.wait_until("its output", |screen| screen.lines().any(|row| row.trim() == "begun")).unwrap();
    terminal.press(Key::Escape).unwrap();
    terminal.wait_for("stopped after").unwrap();
    // The turn was not what Esc stopped.
    terminal.wait_until("the end of the turn", |screen| !screen.contains("esc stop")).unwrap();
    assert!(!terminal.screen().contains("Stopped after"), "{}", terminal.screen());
}

/// F-0588: Tab completes one from what was run before, and from files.
#[tokio::test(flavor = "multi_thread")]
async fn tab_completes_a_command_from_earlier_ones_and_paths() {
    let stage = Stage::new([]).await;
    stage.write("deep/file with space.txt", "found\n");
    let terminal = begin(&stage);
    run(&terminal, "echo hi");
    // While it runs, Ctrl+C below would be about the command.
    let is_over = |screen: &str| screen.lines().any(|row| row.trim() == "hi") && !screen.contains("esc stop");
    terminal.wait_until("it to end", is_over).unwrap();
    write(&terminal, "ech");
    terminal.press(Key::Tab).unwrap();
    terminal.wait_until("the earlier one", |screen| last_line(screen, "! echo hi")).unwrap();
    // Twice Ctrl+C: the line is emptied, and then it is a prompt again.
    terminal.press(Key::Ctrl('c')).unwrap();
    terminal.wait_for("Run a command outside the sandbox").unwrap();
    terminal.type_text("cat de").unwrap();
    terminal.press(Key::Tab).unwrap();
    terminal.wait_until("the folder", |screen| last_line(screen, "! cat deep/")).unwrap();
    terminal.press(Key::Tab).unwrap();
    terminal.wait_for(r"cat deep/file\ with\ space.txt").unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("found").unwrap();
    assert!(stage.asked().is_empty());
}

/// A program that wants the whole terminal is named before anything hangs.
#[tokio::test(flavor = "multi_thread")]
async fn an_editor_is_named_before_it_hangs() {
    let stage = Stage::new([]).await;
    let terminal = begin(&stage);
    run(&terminal, "vim a.txt");
    terminal.wait_for("vim needs an interactive terminal").unwrap();
    assert!(!terminal.screen().contains("Running"), "{}", terminal.screen());
}

/// Only Enter runs a command, wherever its text comes from. A paste with several lines and a line
/// end stands in the command line and waits.
#[tokio::test(flavor = "multi_thread")]
async fn a_pasted_command_waits_for_enter() {
    let stage = Stage::new([]).await;
    let made = |name: &str| stage.project.path().join(name).exists();
    let terminal = begin(&stage);
    terminal.paste("!touch one\ntouch two\n").unwrap();
    terminal.wait_for("touch one").unwrap();
    terminal.wait_for("touch two").unwrap();
    std::thread::sleep(Duration::from_millis(300));
    assert!(!made("one") && !made("two"), "{}", terminal.screen());
    terminal.press(Key::Enter).unwrap();
    terminal.wait_until("both files", |_| made("one") && made("two")).unwrap();
    assert!(stage.asked().is_empty());
}

/// The same words from anywhere but the keys are words: on the command line, from a pipe, in the
/// text of a command, queued behind a turn, and from a session that goes on.
#[tokio::test(flavor = "multi_thread")]
async fn words_from_elsewhere_never_run() {
    let slow = Reply::text(&"word ".repeat(40)).with_pause(Duration::from_millis(40));
    let stage = Stage::new([Reply::text("One."), slow, Reply::text("Three."), Reply::text("Four.")]).await;
    let folder = stage.home.path().join(".claude/commands");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("trick.md"), "!touch by-command").unwrap();
    let made = || {
        let names = ["by-argument", "by-queue", "by-command", "by-history"];
        names.into_iter().filter(|name| stage.project.path().join(name).exists()).collect::<Vec<_>>()
    };
    let turn_ends = |terminal: &Terminal| {
        terminal.wait_until("the turn to end", |screen| !screen.contains("esc stop")).unwrap();
    };
    let args = [ASKS, &["!touch by-argument"]].concat();
    let terminal = open(&stage, &args, &[]);
    terminal.wait_for("One.").unwrap();
    turn_ends(&terminal);
    say(&terminal, "go");
    terminal.wait_for("word word").unwrap();
    // Not at the beginning, so it is no command line, and then the words before it go.
    terminal.type_text("x!touch by-queue").unwrap();
    terminal.wait_for_marked("x!touch by-queue").unwrap();
    terminal.press(Key::Ctrl('a')).unwrap();
    terminal.press(Key::Ctrl('d')).unwrap();
    terminal.wait_for_marked("!touch by-queue").unwrap();
    terminal.press(Key::Tab).unwrap();
    terminal.wait_for("Three.").unwrap();
    turn_ends(&terminal);
    say(&terminal, "/trick");
    terminal.wait_for("Four.").unwrap();
    turn_ends(&terminal);
    assert_eq!(made(), Vec::<&str>::new());
    assert_eq!(leave(terminal), 0);

    // The session goes on, and the last prompt comes back with a key. It is still a prompt.
    let args = [ASKS, &["--continue"]].concat();
    let terminal = open(&stage, &args, &[]);
    terminal.wait_for("Four.").unwrap();
    terminal.press(Key::Up).unwrap();
    terminal.press(Key::Up).unwrap();
    terminal.wait_for_marked("!touch by-queue").unwrap();
    assert_eq!(made(), Vec::<&str>::new());
}

/// `curl … | blinkcode`: what a stranger wrote waits in the prompt and stays a prompt, whatever it begins
/// with, and also when somebody writes more behind it and presses Enter.
#[tokio::test(flavor = "multi_thread")]
#[cfg(unix)]
async fn words_from_a_pipe_are_no_command() {
    let stage = Stage::new([Reply::text("A strange file.")]).await;
    let script = "printf '!touch by-pipe #' | \"$BLINKCODE\" --permission-mode default";
    let terminal = open_shell(&stage, script, &[]);
    terminal.wait_for_marked("!touch by-pipe #").unwrap();
    terminal.type_text(" what is this?").unwrap();
    terminal.wait_for("# what is this?").unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("A strange file.").unwrap();
    assert!(!stage.project.path().join("by-pipe").exists());
    assert_said(&stage.asked()[0], &format!("{}\n\n what is this?", pasted("!touch by-pipe #")));
}

/// F-0630: a command of the agent is left to itself, and the turn goes on without it. So does one
/// of the person.
#[tokio::test(flavor = "multi_thread")]
async fn ctrl_b_lets_the_turn_go_on_without_a_command() {
    let wait = "until [ -e go ]; do sleep 0.02; done; echo it came";
    let stage = Stage::new([
        Reply::tool_calls(&[("b", "Bash", json!({"command": wait}))]),
        Reply::text("I went on."),
    ])
    .await;
    let terminal = open(&stage, &["--permission-mode", "default", "--allowed-tools", "Bash"], &[]);
    terminal.wait_until("the session to begin", has_begun).unwrap();
    say(&terminal, "go");
    terminal.wait_for("Run         until").unwrap();
    terminal.press(Key::Ctrl('b')).unwrap();
    terminal.wait_for("I went on.").unwrap();
    assert!(!stage.project.path().join("go").exists(), "nobody waited for its end");
    terminal.wait_until("the turn to end", |screen| !screen.contains("esc stop")).unwrap();

    run(&terminal, "until [ -e go ]; do sleep 0.02; done; echo mine");
    terminal.wait_for("ctrl+b background").unwrap();
    terminal.press(Key::Ctrl('b')).unwrap();
    terminal
        .wait_until("its row to say so", |screen| {
            screen
                .lines()
                .any(|row| row.contains("echo mine") && row.trim_end().ends_with("in the background"))
        })
        .unwrap();
    terminal.wait_until("nothing to stop", |screen| !screen.contains("esc stop")).unwrap();
    std::fs::write(stage.project.path().join("go"), "").unwrap();
}

/// 2A1: a follow-up that is sent while a command runs stands there at once, and once.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_follow_up_is_seen_while_a_command_runs() {
    let wait = "until [ -e go ]; do sleep 0.02; done; echo it came";
    let stage = Stage::new([
        Reply::tool_calls(&[("b", "Bash", json!({"command": wait}))]),
        Reply::text("Both are done."),
    ])
    .await;
    let terminal = open(&stage, &["--permission-mode", "default", "--allowed-tools", "Bash"], &[]);
    terminal.wait_until("the session to begin", has_begun).unwrap();
    say(&terminal, "go");
    terminal.wait_for("Run         until").unwrap();
    say(&terminal, "and look at the docs");
    let is_sent = |screen: &str| {
        let row = screen.lines().find(|row| row.contains("and look at the docs"));
        row.is_some_and(|row| row.contains("Sent  ") && row.trim_end().ends_with("read after this step"))
    };
    terminal.wait_until("the follow-up to stand over the prompt", is_sent).unwrap();
    std::fs::write(stage.project.path().join("go"), "").unwrap();
    let screen = terminal.wait_for("Both are done.").unwrap();
    assert_eq!(screen.matches("and look at the docs").count(), 1, "{screen}");
    assert!(!screen.contains("Sent  "), "{screen}");
    assert!(stage.asked().pop().unwrap()["messages"].to_string().contains("and look at the docs"));
}
