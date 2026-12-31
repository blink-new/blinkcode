//! What the agent shows and asks while it works, at the real program in a terminal.

#![allow(clippy::unwrap_used, reason = "a test that can't start its program should fail")]

mod support;

use blinkcode_testkit::{
    Answers, Key, Reply, Terminal, TerminalOptions,
    look::{has_choice, is_chosen, is_idle},
};
use serde_json::{Value, json};
use support::*;

fn open(stage: &Stage) -> Terminal {
    let given = stage.command(&[]);
    let env = given.as_std().get_envs();
    let options = TerminalOptions {
        program: env!("CARGO_BIN_EXE_blinkcode").into(),
        args: Vec::new(),
        cwd: stage.project.path().into(),
        env: env
            .filter_map(|(name, value)| Some((name.to_str()?.to_owned(), value?.to_str()?.to_owned())))
            .collect(),
        rows: 40,
        cols: 100,
    };
    Terminal::start_with(options, Answers::modern("rgb:d9/dc/e3", "rgb:0e/10/15")).unwrap()
}

fn say(terminal: &Terminal, text: &str) {
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    terminal.type_text(text).unwrap();
    terminal.wait_for_marked(text).unwrap();
    terminal.press(Key::Enter).unwrap();
}

/// A question takes no key before the person had a moment to see it. Then its first choice is
/// marked.
fn wait_for_question(terminal: &Terminal, text: &str) -> String {
    terminal.wait_until(text, |screen| screen.contains(text) && is_chosen(screen, "1 ")).unwrap()
}

fn call(stage: &Stage, id: &str, name: &str, input: Value) {
    stage.model.push(Reply::tool_calls(&[(id, name, input)]));
}

/// F-0556: one list that changes. A question holds each state on the screen, so nothing hangs on
/// the speed of the machine.
#[tokio::test(flavor = "multi_thread")]
async fn the_list_of_steps_follows_the_work() {
    let stage = Stage::new([]).await;
    let steps = |first: &str, second: &str| json!({"todos": [{"content": "Read the code", "status": first}, {"content": "Write it", "status": second}]});
    let go_on = |text: &str| json!({"questions": [{"question": text, "options": [{"label": "Yes"}, {"label": "No"}]}]});
    call(&stage, "c1", "TodoWrite", steps("in_progress", "pending"));
    call(&stage, "c2", "AskUserQuestion", go_on("Shall I write?"));
    call(&stage, "c3", "TodoWrite", steps("completed", "in_progress"));
    call(&stage, "c4", "AskUserQuestion", go_on("Is it right?"));
    call(&stage, "c5", "TodoWrite", steps("completed", "completed"));
    stage.model.push(Reply::text("All done."));
    let terminal = open(&stage);
    say(&terminal, "do it");

    let screen = wait_for_question(&terminal, "Shall I write?");
    assert!(screen.contains("▸ Read the code") && screen.contains("○ Write it"), "{screen}");
    terminal.type_text("1").unwrap();
    let screen = wait_for_question(&terminal, "Is it right?");
    assert!(screen.contains("✓ Read the code") && screen.contains("▸ Write it"), "{screen}");
    assert!(!screen.contains("▸ Read the code"), "it is one list, and not one for each change: {screen}");
    terminal.type_text("1").unwrap();
    let screen = terminal.wait_for("All done.").unwrap();
    assert!(screen.contains("✓ Read the code") && screen.contains("✓ Write it"), "{screen}");
}

/// F-0557: the second choice, several of them, and an answer nobody offered.
#[tokio::test(flavor = "multi_thread")]
async fn a_question_takes_a_choice_several_or_own_words() {
    let stage = Stage::new([]).await;
    let choices = |labels: &[&str]| labels.iter().map(|label| json!({"label": label})).collect::<Vec<_>>();
    let questions = json!({"questions": [
        {"question": "Which color?", "options": choices(&["Red", "Blue"])},
        {"question": "Which sizes?", "options": choices(&["Small", "Medium", "Large"]), "multiSelect": true},
        {"question": "Until when?", "options": choices(&["Today", "Tomorrow"])},
    ]});
    call(&stage, "c1", "AskUserQuestion", questions);
    stage.model.push(Reply::text("Thank you."));
    let terminal = open(&stage);
    say(&terminal, "make shirts");

    wait_for_question(&terminal, "Which color?");
    terminal.type_text("2").unwrap();
    wait_for_question(&terminal, "Which sizes?");
    terminal.type_text("1").unwrap();
    terminal.wait_for("✓ Small").unwrap();
    terminal.type_text("3").unwrap();
    terminal.wait_for("✓ Large").unwrap();
    terminal.press(Key::Enter).unwrap();
    wait_for_question(&terminal, "Until when?");
    terminal.type_text("before the party").unwrap();
    terminal.wait_until("the choice", |screen| has_choice(screen, "3 before the party")).unwrap();
    terminal.press(Key::Enter).unwrap();
    // All answers are shown once more before they go out.
    terminal.wait_until("the mark", |screen| is_chosen(screen, "4   Send these answers")).unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("Thank you.").unwrap();

    let told = "Which color?\n→ Blue\nWhich sizes?\n→ Small, Large\nUntil when?\n→ before the party";
    assert_eq!(last_text(&stage.asked()[1]), told);
}
