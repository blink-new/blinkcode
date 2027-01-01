//! `/goal`, `/loop` and `/schedule` at the real program in a terminal: what a person types, and what they see.
#![allow(clippy::unwrap_used, reason = "a test that can't start its program should fail")]

mod support;

use std::time::Duration;

use blinkcode_testkit::{
    Key, Reply, Terminal,
    look::{Marks, is_chosen, is_idle},
};
use serde_json::json;
use support::{
    person::{leave, open, say},
    *,
};

const MODE: [&str; 2] = ["--permission-mode", "default"];

/// The row of the goal, with single spaces.
fn goal_row(screen: &str) -> Option<String> {
    let close = |row: &str| row.split_whitespace().collect::<Vec<_>>().join(" ");
    let says = |row: &String| [" round ", " rests"].iter().any(|word| row.contains(word));
    screen.lines().map(close).find(|row| row.starts_with("Goal ") && says(row))
}

/// The screen as one text, because a long line goes over several rows.
fn words(screen: &str) -> String {
    screen.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn wait_for_words(terminal: &Terminal, wanted: &str) -> String {
    words(&terminal.wait_until(wanted, |screen| words(screen).contains(wanted)).unwrap())
}

/// A computer that doesn't know its time zone, as many containers, has "(UTC)" behind the time.
fn comes_every_day(terminal: &Terminal) {
    wait_for_words(terminal, "“read the log” comes every day at 9:00");
    wait_for_words(terminal, ", for 30d at most.");
}

fn type_command(terminal: &Terminal, text: &str) {
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    say(terminal, text);
}

/// F-0269: a row says how far a goal is, also in a small window. Esc ends the round, the goal rests, and
/// the screen says how it goes on: now, and after the program was closed.
#[tokio::test(flavor = "multi_thread")]
async fn a_goal_on_the_screen_rests_after_esc_and_goes_on() {
    let first = Reply::text("One is left.\nGOAL: open");
    let stage = Stage::new([first, Reply::text("I look at it.").hangs_after(1)]).await;
    let terminal = open(&stage, &MODE, &[]);
    type_command(&terminal, "/goal for 2h max $3 every light in the house is off");
    let set = "The goal gets 2h and $3.00: every light in the house is off. /goal stop stops it";
    wait_for_words(&terminal, set);
    let in_round = |screen: &str| goal_row(screen).is_some_and(|row| row.contains(" round 2 "));
    let row = goal_row(&terminal.wait_until("the second round", in_round).unwrap()).unwrap();
    assert!(row.starts_with("Goal every light in the house is off round 2 "), "{row}");
    assert!(row.contains("s of 2h $0.0") && row.ends_with(" of $3.00"), "{row}");

    terminal.resize(24, 60).unwrap();
    let is_small = |screen: &str| {
        let row = screen.lines().find(|row| row.trim_start().starts_with("Goal "));
        row.is_some_and(|row| {
            row.contains("every light in") && row.contains("round 2") && row.contains("s of 2h")
        }) && screen.contains("esc")
    };
    terminal.wait_until("the row in a small window", is_small).unwrap();
    terminal.resize(40, 100).unwrap();
    terminal.wait_until("the whole row", in_round).unwrap();

    terminal.press(Key::Escape).unwrap();
    wait_for_words(&terminal, "The goal rests: you stopped it. /goal go on continues it");
    let rests = |screen: &str| goal_row(screen).is_some_and(|row| row.contains("rests /goal go on"));
    terminal.wait_until("the row of a goal that rests", rests).unwrap();
    assert_eq!(leave(terminal), 0);

    let terminal = open(&stage, &[&MODE[..], &["--continue"]].concat(), &[]);
    terminal.wait_until("the goal after a resume", rests).unwrap();
    assert_eq!(stage.asked().len(), 2, "nothing goes on by itself");
    type_command(&terminal, "/goal");
    let page = wait_for_words(&terminal, "Rests you stopped it");
    assert!(page.contains("every light in the house is off") && page.contains("esc back"), "{page}");
    terminal.press(Key::Escape).unwrap();
    stage.model.push(Reply::text("One of them has no switch.\nGOAL: impossible"));
    // As it is called elsewhere.
    type_command(&terminal, "/goal resume");
    wait_for_words(&terminal, "The work on the goal goes on, for ");
    wait_for_words(&terminal, "The goal is not reached: the agent says that nobody can reach it");
    terminal.wait_until("no row any more", |screen| goal_row(screen).is_none()).unwrap();
    let last = stage.asked().pop().unwrap();
    assert!(last_text(&last).contains("Round 3 of the goal."), "{}", last_text(&last));
}

/// F-0269: undo takes back all that a goal did, in one step, and the goal with it. Its words are back in the prompt.
/// Asking how it stands makes no step of its own.
#[tokio::test(flavor = "multi_thread")]
async fn undo_goes_back_to_before_a_goal() {
    let write = |content: &str| {
        Reply::tool_calls(&[("w", "Write", json!({"file_path": "lights.txt", "content": content}))])
    };
    let stage = Stage::new([
        write("one\n"),
        Reply::text("One is left.\nGOAL: open"),
        write("two\n"),
        Reply::text("The other has no switch.\nGOAL: impossible"),
    ])
    .await;
    let terminal = open(&stage, &["--permission-mode", "bypass"], &[]);
    type_command(&terminal, "/goal every light is off");
    wait_for_words(&terminal, "The goal is not reached: the agent says that nobody can reach it");
    assert_eq!(stage.read("lights.txt"), "two\n");

    type_command(&terminal, "/undo");
    terminal.wait_until("the plan", |screen| is_chosen(screen, "1 ")).unwrap();
    wait_for_words(&terminal, "Back to before “/goal every light is off”");
    terminal.press(Key::Enter).unwrap();
    terminal
        .wait_until("the file to be gone", |_| !stage.project.path().join("lights.txt").exists())
        .unwrap();
    let screen = terminal.wait_for_marked("/goal every light is off").unwrap();
    assert!(goal_row(&screen).is_none(), "{screen}");
    terminal.press(Key::Ctrl('u')).unwrap();
    type_command(&terminal, "/goal");
    wait_for_words(&terminal, "There is no goal.");
    terminal.press(Key::Escape).unwrap();

    // One that still rests goes with its step, and comes back with it.
    stage.model.push(Reply::tool_calls(&[("w", "Write", json!({"file_path": "doors.txt", "content": "x"}))]));
    stage.model.push(Reply::text("I look at it.").hangs_after(1));
    type_command(&terminal, "/goal every door is shut");
    stage.until_asked(6).await;
    terminal.press(Key::Escape).unwrap();
    let rests = |screen: &str| goal_row(screen).is_some_and(|row| row.contains("every door is shut rests"));
    terminal.wait_until("the goal to rest", rests).unwrap();
    type_command(&terminal, "/undo");
    terminal.wait_until("the plan", |screen| is_chosen(screen, "1 ")).unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_until("the goal to be gone", |screen| goal_row(screen).is_none()).unwrap();
    terminal.wait_for_marked("/goal every door is shut").unwrap();
    terminal.press(Key::Ctrl('u')).unwrap();
    type_command(&terminal, "/redo");
    terminal.wait_until("the goal to be back", rests).unwrap();
    assert!(stage.project.path().join("doors.txt").exists());
    stage.model.push(Reply::text("One has no lock.\nGOAL: impossible"));
    type_command(&terminal, "/goal go on");
    wait_for_words(&terminal, "One has no lock.");
}

/// F-0269: a program that was killed leaves a goal that rests, and a session to go on with, though nothing but
/// the goal was typed in it.
#[tokio::test(flavor = "multi_thread")]
async fn a_goal_whose_program_was_killed_rests() {
    let stage = Stage::new([Reply::text("I look.").hangs_after(1)]).await;
    let terminal = open(&stage, &MODE, &[]);
    type_command(&terminal, "/goal all tests pass");
    stage.until_asked(1).await;
    terminal.wait_until("the first round", |screen| screen.contains("round 1")).unwrap();
    drop(terminal);

    let terminal = open(&stage, &[&MODE[..], &["--continue"]].concat(), &[]);
    wait_for_words(&terminal, "The goal rests: the program was closed. /goal go on continues it");
    let rests = |screen: &str| goal_row(screen).is_some_and(|row| row.contains("rests /goal go on"));
    terminal.wait_until("the row of a goal that rests", rests).unwrap();
    // As it is called elsewhere. It stops the goal, and never becomes one.
    type_command(&terminal, "/goal Clear");
    wait_for_words(&terminal, "The goal rests: you stopped it.");
    assert_eq!(stage.asked().len(), 1);
}

/// F-0269: in the first session of all the price of the model comes after the start. A goal that is typed before
/// that waits for it, and doesn't end with a budget that nobody has used.
#[tokio::test(flavor = "multi_thread")]
async fn a_goal_typed_before_the_price_is_known_waits_for_it() {
    let stage = Stage::new([Reply::text("Nobody can.\nGOAL: impossible")]).await;
    let list = serde_json::json!({"data": [{"id": MODEL, "type": "language", "context_window": 200_000,
        "prices": [{"unit": "input_token", "per": 1_000_000, "usd": 1.0},
                   {"unit": "output_token", "per": 1_000_000, "usd": 5.0}]}]});
    let late = Reply::json(list).with_pause(Duration::from_millis(1_500));
    stage.model.route("/api/v1/ai/models", late);
    let terminal = open(&stage, &MODE, &[]);
    type_command(&terminal, "/goal square the circle");
    let screen =
        wait_for_words(&terminal, "The goal is not reached: the agent says that nobody can reach it");
    assert!(!screen.contains("used up") && !screen.contains("no known price"), "{screen}");
}

/// F-0269: the last line says whether a command showed it, and one before says why another round comes. What the agent
/// writes for the program stands nowhere.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn the_end_of_a_goal_says_what_proves_it() {
    let check = Reply::tool_calls(&[("b", "Bash", serde_json::json!({"command": "sh ./run_tests.sh"}))]);
    let stage = Stage::new([check, Reply::text("They pass.\nGOAL: reached")]).await;
    stage.write("run_tests.sh", "echo '3 passed in 0.01s'\n");
    let terminal = open(&stage, &["--permission-mode", "bypass"], &[]);
    type_command(&terminal, "/goal all tests pass");
    wait_for_words(&terminal, "The goal is reached: sh ./run_tests.sh passed after the last change");
    terminal.wait_until("no row any more", |screen| goal_row(screen).is_none()).unwrap();

    let answers = ["It reads well.\nGOAL: reached", "Read it yourself.\nGOAL: reached"];
    let stage = Stage::new(answers.map(Reply::text)).await;
    let terminal = open(&stage, &MODE, &[]);
    type_command(&terminal, "/goal the text is friendly");
    wait_for_words(&terminal, "The goal is reached: the agent says so, and no command proves it");
    let screen = terminal.wait_until("no row any more", |screen| goal_row(screen).is_none()).unwrap();
    wait_for_words(&terminal, "No command has shown that the goal is reached, so the agent looks for one");
    assert!(screen.contains("It reads well.") && screen.contains("Read it yourself."), "{screen}");
    assert!(!screen.contains("GOAL:"), "{screen}");
}

/// With `--help` they say how they are used, and nothing begins.
#[tokio::test(flavor = "multi_thread")]
async fn goals_loops_and_schedules_say_how_they_are_used() {
    let stage = Stage::new([]).await;
    let terminal = open(&stage, &MODE, &[]);
    for (command, said) in [
        ("/goal --help", "The agent works round after round until a command shows that it is reached"),
        ("/loop -h", "The prompt comes again every 5 minutes"),
        ("/schedule help", "It comes by itself at that time"),
    ] {
        type_command(&terminal, command);
        wait_for_words(&terminal, said);
    }
    assert!(goal_row(&terminal.screen()).is_none(), "{}", terminal.screen());
    assert!(stage.asked().is_empty());
    assert_eq!(leave(terminal), 0);
}

/// F-0270: a loop comes again and again, and Esc ends it, also while it waits for its next round.
#[tokio::test(flavor = "multi_thread")]
async fn a_loop_on_the_screen_ends_with_esc() {
    let stage = Stage::new((0..40).map(|n| Reply::text(&format!("hi {n}")))).await;
    let terminal = open(&stage, &MODE, &[]);
    type_command(&terminal, "/loop 1s say hi");
    wait_for_words(
        &terminal,
        "“say hi” comes every 1s, for 24h at most, or until you leave. /loop stop ends it",
    );
    wait_for_words(&terminal, "“say hi” comes now, round 2");
    terminal.press(Key::Escape).unwrap();
    wait_for_words(&terminal, "“say hi” comes no more: you stopped it");

    type_command(&terminal, "/loop 1h look at the build");
    wait_for_words(&terminal, "“look at the build” comes every 1h");
    let row = |screen: &str| screen.lines().any(|row| row.contains("Loop") && row.contains("/loop stop"));
    terminal.wait_until("a row that says that it runs", row).unwrap();
    let count = stage.asked().len();
    terminal.wait_until("the end of its round", is_idle).unwrap();
    terminal.press(Key::Escape).unwrap();
    wait_for_words(&terminal, "“look at the build” comes no more: you stopped it");
    terminal.wait_until("no row any more", |screen| !row(screen)).unwrap();
    assert!(stage.asked().len() <= count + 1, "no round after that");
}

/// F-0271: a list of what is planned, where Enter takes nothing away and `x` does. Dollars stand there only for
/// whoever set a budget. The others are there after the program was closed.
#[tokio::test(flavor = "multi_thread")]
async fn planned_prompts_are_listed_and_taken_away() {
    let stage = Stage::new([Reply::text("Called.")]).await;
    let terminal = open(&stage, &MODE, &[]);
    type_command(&terminal, "/schedule");
    wait_for_words(&terminal, "Nothing is planned.");
    type_command(&terminal, "/schedule in 90m max $1 write the summary");
    wait_for_words(&terminal, ", for $1.00 at most. /schedule shows it");
    type_command(&terminal, "/schedule daily 9:00 read the log");
    comes_every_day(&terminal);
    type_command(&terminal, "/schedule in 1s call them");
    wait_for_words(&terminal, "“call them” comes now");
    wait_for_words(&terminal, "Called.");

    type_command(&terminal, "/schedule");
    let page = wait_for_words(&terminal, "x remove");
    assert!(page.contains("Planned prompts") && page.contains("read the log every day at 9:00"), "{page}");
    assert!(page.contains("$0.00 of $1.00") && !page.contains("$5"), "nobody set the other one: {page}");
    if !terminal.screen().marks("write the summary") {
        terminal.press(Key::Down).unwrap();
        terminal.wait_for_marked("write the summary").unwrap();
    }
    // Nobody can have read it before that.
    std::thread::sleep(Duration::from_millis(700));
    terminal.press(Key::Enter).unwrap();
    std::thread::sleep(Duration::from_millis(700));
    assert!(terminal.screen().contains("write the summary"), "Enter takes nothing away");
    terminal.type_text("x").unwrap();
    terminal.wait_until("one is left", |screen| !screen.contains("write the summary")).unwrap();
    assert!(terminal.screen().contains("read the log"), "{}", terminal.screen());
    terminal.press(Key::Escape).unwrap();
    wait_for_words(&terminal, "“write the summary” comes no more: you ended it");
    assert_eq!(leave(terminal), 0);

    let terminal = open(&stage, &[&MODE[..], &["--continue"]].concat(), &[]);
    wait_for_words(&terminal, "“write the summary” comes no more: you ended it");
    type_command(&terminal, "/schedule");
    let page = wait_for_words(&terminal, "x remove");
    assert!(page.contains("read the log every day at 9:00") && !page.contains("write the summary"), "{page}");
}

/// The three commands stand in the list behind `/` and in the help.
#[tokio::test(flavor = "multi_thread")]
async fn the_commands_are_found() {
    let stage = Stage::new([]).await;
    let terminal = open(&stage, &MODE, &[]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    for name in ["goal", "loop", "schedule"] {
        terminal.type_text(&format!("/{name}")).unwrap();
        terminal.wait_until(name, |screen| screen.marks(&format!("/{name}"))).unwrap();
        let is_listed = |screen: &str| screen.matches(&format!("/{name}")).count() >= 2;
        terminal.wait_until("its row in the list", is_listed).unwrap();
        terminal.press(Key::Escape).unwrap();
        terminal.press(Key::Ctrl('c')).unwrap();
        terminal.wait_until("an empty prompt", is_idle).unwrap();
    }
    assert!(stage.asked().is_empty());
}

/// F-0269, F-0271: the same in plain lines. Each round has a line, because no row stands anywhere.
#[tokio::test(flavor = "multi_thread")]
async fn goals_and_plans_in_plain_lines() {
    let answers = ["Not yet.\nGOAL: open", "Nobody can.\nGOAL: impossible"];
    let stage = Stage::new(answers.map(Reply::text)).await;
    let terminal = open(&stage, &["--plain", "--permission-mode", "default"], &[]);
    terminal.wait_for("/help lists the commands").unwrap();
    terminal.type_text("/goal square the circle\r").unwrap();
    wait_for_words(&terminal, "The goal gets 8h: square the circle. /goal stop stops it.");
    wait_for_words(&terminal, "Goal: round 2, ");
    let screen = wait_for_words(
        &terminal,
        "The goal is not reached: the agent says that nobody can reach it. Your turn.",
    );
    assert_eq!(screen.matches("Your turn.").count(), 1, "only at the end: {screen}");
    terminal.type_text("/goal\r").unwrap();
    wait_for_words(&terminal, "There is no goal.");
    terminal.type_text("/schedule daily 9:00 read the log\r").unwrap();
    comes_every_day(&terminal);
    terminal.type_text("/schedule\r").unwrap();
    wait_for_words(&terminal, "1: read the log, every day at 9:00.");
    terminal.type_text("/schedule stop 1\r").unwrap();
    wait_for_words(&terminal, "“read the log” comes no more: you ended it.");
}
