//! A question beside the work: its page, and what stays out of the conversation.

#![allow(clippy::unwrap_used, reason = "a test that can't read its events should fail")]

mod support;

use blinkcode_protocol::Command;
use blinkcode_testkit::look::Marks as _;
use blinkcode_tui::{Code, Effect};
use serde_json::json;
use support::*;

fn at_work() -> Person {
    let mut person = Person::with_agents(0);
    person.size = (100, 30);
    person.sees(None, message("user", "repair the cart"));
    person.screen();
    person
}

fn asks(person: &mut Person, words: &str) -> String {
    person.types(words);
    person.press(Code::Enter)
}

fn answers(person: &mut Person, question: &str, answer: &str) {
    person.sees(None, json!({"type": "beside", "question": question, "answer": answer}));
}

fn questions(person: &mut Person) -> Vec<String> {
    let asked = |command| if let Command::Beside { question } = command { Some(question) } else { None };
    person.sent().into_iter().filter_map(asked).collect()
}

/// F-0239: the answer has a page of its own, the work goes on below it, and nothing of it is in the conversation.
#[test]
fn an_answer_beside_the_work_has_its_own_page() {
    let mut person = at_work();
    let screen = asks(&mut person, "/btw why is cart.rs so long?");
    assert_eq!(questions(&mut person), ["why is cart.rs so long?"]);
    for words in ["Beside the work", "not part of the conversation", "why is cart.rs so long?", "Thinking"] {
        assert!(screen.contains(words), "{words} is missing: {screen}");
    }
    person.waits(2_000);
    assert!(person.screen().contains("Thinking    2s"), "{}", person.screen());
    answers(&mut person, "why is cart.rs so long?", "It has the **prices** as well.");
    let screen = person.screen();
    assert!(screen.contains("It has the prices as well.") && !screen.contains("Thinking    "), "{screen}");
    person.app.take_effects();
    person.types("c");
    let copies = Effect::Copy { text: "It has the **prices** as well.".into(), what: "the answer".into() };
    assert!(person.app.take_effects().contains(&copies));
    let screen = person.press(Code::Escape);
    assert!(!screen.contains("prices") && !screen.contains("so long"), "{screen}");
    assert!(screen.contains("esc stop"), "the work went on: {screen}");
    assert!(asks(&mut person, "/btw").contains("It has the prices as well."), "{}", person.screen());
}

/// Who has closed the page hears that the answer is there, and several questions are beside each other.
#[test]
fn no_answer_gets_lost() {
    let mut person = at_work();
    asks(&mut person, "/btw one?");
    person.press(Code::Escape);
    asks(&mut person, "/side two?");
    assert_eq!(questions(&mut person), ["one?", "two?"]);
    person.press(Code::Escape);
    answers(&mut person, "two?", "The second.");
    assert!(person.screen().contains("/btw shows it"), "{}", person.screen());
    let screen = asks(&mut person, "/btw");
    assert!(screen.contains("The second.") && screen.contains("2 of 2"), "{screen}");
    let screen = person.press(Code::Left);
    assert!(screen.contains("one?") && screen.contains("Thinking") && !screen.contains("c copy"), "{screen}");
    answers(&mut person, "one?", "There is no answer: it is offline.");
    assert!(person.screen().contains("There is no answer"), "{}", person.screen());
    assert!(person.press(Code::Right).contains("The second."), "{}", person.screen());
    assert!(person.press(Code::Right).contains("The second."), "{}", person.screen());
}

/// Nothing is asked that costs something and can't be answered.
#[test]
fn without_a_conversation_nothing_is_asked() {
    let mut person = Person::with_agents(0);
    person.app = blinkcode_tui::App::new(blinkcode_tui::Options { still: true, ..Default::default() });
    person.screen();
    assert!(asks(&mut person, "/btw").contains("Ask something beside the work"), "{}", person.screen());
    assert!(asks(&mut person, "/btw why?").contains("send it as a prompt"), "{}", person.screen());
    assert_eq!(questions(&mut person), [""; 0]);
    assert!(person.types("x").marks("x"));
}

/// A question for the person comes over the page, and the page is there again after it.
#[test]
fn a_permission_comes_over_the_page() {
    let mut person = at_work();
    asks(&mut person, "/btw why?");
    person.asks(None, "p", "rm -rf dist");
    let screen = person.screen();
    assert!(screen.contains("rm -rf dist") && !screen.contains("Beside the work"), "{screen}");
}

/// Whoever pasted a long question came for the answer: it stands in the same window.
#[test]
fn a_long_question_leaves_room_for_its_answer() {
    for size in [(80, 24), (120, 40)] {
        let mut person = at_work();
        person.size = size;
        let question = (1..=30).map(|n| format!("line {n} of a log")).collect::<Vec<_>>().join("\n");
        person.types("/btw ");
        person.app.input(blinkcode_tui::Input::Paste(question));
        person.press(Code::Enter);
        let question = questions(&mut person).remove(0);
        answers(&mut person, &question, "The disk is full.");
        let screen = person.screen();
        assert!(screen.contains("line 1 of") && screen.contains("line 3 of a log …"), "{size:?} {screen}");
        assert!(!screen.contains("line 4 of") && screen.contains("The disk is full."), "{size:?} {screen}");
    }
    let mut person = at_work();
    asks(&mut person, "/btw why?");
    answers(&mut person, "why?", "So.");
    assert!(!person.screen().contains('…'), "a short one is whole: {}", person.screen());
}

#[test]
fn it_fits_every_window() {
    for size in [(200, 60), (80, 24), (60, 20), (40, 14), (20, 8), (5, 3), (1, 1)] {
        let mut person = at_work();
        let question = format!("why {}?", "so long ".repeat(60).trim());
        person.app.input(blinkcode_tui::Input::Paste(format!("/btw {question}")));
        person.press(Code::Enter);
        answers(&mut person, &question, &"many words and `code` ".repeat(200));
        person.size = size;
        for _ in 0..30 {
            person.press(Code::Down);
        }
        let screen = person.screen();
        assert!(screen.lines().count() <= size.1, "{size:?}: {screen}");
    }
}
