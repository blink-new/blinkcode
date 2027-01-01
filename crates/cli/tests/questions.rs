//! Questions of the model in the real program: chosen, written, changed again, and sent together.

#![allow(clippy::unwrap_used, reason = "a test that can't start its program should fail")]

mod support;

use blinkcode_testkit::{
    Key, Reply, Terminal,
    look::{has_begun, has_choice, is_chosen},
};
use serde_json::{Value, json};
use support::{person::*, *};

fn question(header: &str, options: &[&str], many: bool) -> Value {
    let options: Vec<_> =
        options.iter().map(|label| json!({"label": label, "description": format!("Why {label}")})).collect();
    json!({"question": format!("Which {header}?"), "header": header, "options": options, "multiSelect": many})
}

async fn asked(questions: Value) -> (Stage, Terminal) {
    let ask = Reply::tool_calls(&[("q", "AskUserQuestion", json!({"questions": questions}))]);
    let stage = Stage::new([ask, Reply::text("Thank you.")]).await;
    let terminal = open(&stage, &[], &[]);
    terminal.wait_until("the session to begin", has_begun).unwrap();
    say(&terminal, "go");
    // The mark is there once a key counts.
    terminal.wait_until("the mark", |screen| is_chosen(screen, "1 ")).unwrap();
    (stage, terminal)
}

/// F-0557: the second one, several ones, and words of one's own.
#[tokio::test(flavor = "multi_thread")]
async fn one_question_is_answered_with_a_number_with_several_or_in_words() {
    for (many, answer, wanted) in [
        (false, "number", "SQLite"),
        (true, "several", "Postgres, Redis"),
        (false, "words", "neither of them"),
    ] {
        let (stage, terminal) =
            asked(json!([question("database", &["Postgres", "SQLite", "Redis"], many)])).await;
        match answer {
            "number" => terminal.type_text("2").unwrap(),
            "several" => {
                terminal.type_text("1").unwrap();
                terminal.wait_for("✓ Postgres").unwrap();
                terminal.type_text("3").unwrap();
                terminal.wait_for("✓ Redis").unwrap();
                terminal.press(Key::Enter).unwrap();
            }
            _ => {
                terminal.type_text("neither of them").unwrap();
                terminal.wait_until("the choice", |screen| has_choice(screen, "4 neither of them")).unwrap();
                terminal.press(Key::Enter).unwrap();
            }
        }
        terminal.wait_for("Thank you.").unwrap();
        let told = last_text(stage.asked().last().unwrap());
        assert!(told.contains(wanted), "{answer}: {told}");
    }
}

/// The form says four, and a model that sends six has still asked something. Each of them can be chosen.
#[tokio::test(flavor = "multi_thread")]
async fn six_options_are_shown_and_the_last_one_counts() {
    let options = ["Postgres", "SQLite", "Redis", "MySQL", "Mongo", "Cassandra"];
    let (stage, terminal) = asked(json!([question("database", &options, false)])).await;
    // The window holds fewer rows, and goes along with the mark.
    (0..5).for_each(|_| terminal.press(Key::Down).unwrap());
    terminal.wait_until("the last one", |screen| is_chosen(screen, "6 Cassandra")).unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("Thank you.").unwrap();
    let told = last_text(stage.asked().last().unwrap());
    assert!(told.contains("Cassandra"), "{told}");
}

/// F-0689: the second is answered first, the first one is changed afterwards, and all three go
/// to the model in one piece.
#[tokio::test(flavor = "multi_thread")]
async fn several_questions_are_one_form() {
    let questions = json!([
        question("database", &["Postgres", "SQLite"], false),
        question("style", &["Round", "Square"], false),
        question("tests", &["api", "web", "docs"], true),
    ]);
    let (stage, terminal) = asked(questions).await;
    terminal.wait_for("○ database   ○ style   ○ tests   Send").unwrap();
    terminal.wait_until("the mark", |screen| is_chosen(screen, "1 ")).unwrap();
    terminal.press(Key::Right).unwrap();
    terminal.wait_for("Which style?").unwrap();
    terminal.type_text("2").unwrap();
    terminal.wait_for("Which tests?").unwrap();
    terminal.wait_for("○ database   ✓ style   ○ tests").unwrap();
    terminal.type_text("1").unwrap();
    terminal.wait_for("✓ api").unwrap();
    terminal.type_text("3").unwrap();
    terminal.wait_for("✓ docs").unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("○ Postgres").unwrap();
    terminal.type_text("1").unwrap();
    terminal.wait_for("Your answers").unwrap();
    for part in ["Postgres", "Square", "api, docs"] {
        terminal.wait_for(part).unwrap();
    }
    // The first one once more, and another answer.
    terminal.wait_until("the mark", |screen| is_chosen(screen, "4 ")).unwrap();
    for _ in 0..3 {
        terminal.press(Key::Left).unwrap();
    }
    terminal.wait_for("○ SQLite").unwrap();
    terminal.type_text("2").unwrap();
    terminal.wait_for("SQLite").unwrap();
    terminal.wait_until("the mark", |screen| is_chosen(screen, "4   Send these answers")).unwrap();
    assert_eq!(stage.asked().len(), 1, "nothing went out before");
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("Thank you.").unwrap();
    assert_eq!(stage.asked().len(), 2, "in one piece");
    let told = last_text(stage.asked().last().unwrap());
    for part in ["SQLite", "Square", "api, docs"] {
        assert!(told.contains(part) && !told.contains("Postgres"), "{told}");
    }
}

/// F-0689: Esc sends none of them, and asks before it throws answers away.
#[tokio::test(flavor = "multi_thread")]
async fn esc_sends_none_of_the_answers() {
    let questions = json!([
        question("database", &["Postgres", "SQLite"], false),
        question("style", &["Round", "Square"], false)
    ]);
    let (stage, terminal) = asked(questions).await;
    terminal.wait_until("the mark", |screen| is_chosen(screen, "1 ")).unwrap();
    terminal.type_text("1").unwrap();
    terminal.wait_for("Which style?").unwrap();
    terminal.press(Key::Escape).unwrap();
    terminal.wait_for("esc again discard answers").unwrap();
    assert_eq!(stage.asked().len(), 1);
    terminal.press(Key::Escape).unwrap();
    terminal.wait_for("Stopped after").unwrap();
    // The question goes with the work it belonged to, and the prompt is there again.
    let is_gone = |screen: &str| !screen.contains("Which style?") && screen.contains("Ask a follow-up");
    let screen = terminal.wait_until("the prompt", is_gone).unwrap();
    assert!(screen.contains("not answered"), "{screen}");
    assert_eq!(stage.asked().len(), 1, "no model hears of it: {screen}");
}
