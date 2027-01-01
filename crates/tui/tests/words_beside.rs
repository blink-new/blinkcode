//! Words stand in the prompt and a question comes. Nobody knows whether somebody has ended their sentence or thinks
//! about its next word, so no time that passes makes a yes of what they type.

#![allow(clippy::unwrap_used, reason = "a test that can't read its events should fail")]

mod support;

use blinkcode_protocol::{Command, Event};
use blinkcode_testkit::look::Marks as _;
use blinkcode_tui::{Code, Input, Key, Mouse, MouseKind, Screen};
use serde_json::json;
use support::*;

const WORDS: &str = "please do ";

type Asks = fn(&mut Person);

fn edit(person: &mut Person) {
    person.sees(
        None,
        json!({"type": "permission_requested", "request_id": "r1", "reason": "this mode asks",
            "call": {"id": "c1", "name": "Edit", "arguments": "{}"}, "by_mode": true,
            "access": {"kind": "write", "paths": ["/work/shop/one.txt"]}}),
    );
}

fn plan(person: &mut Person) {
    person.sees(None, json!({"type": "plan_proposed", "request_id": "r1", "plan": "1. Rename it."}));
}

fn own_question(person: &mut Person) {
    let option = |label: &str| json!({"label": label, "description": ""});
    let question =
        json!({"question": "Which one?", "header": "Color", "options": [option("Red"), option("Blue")]});
    person.sees(None, json!({"type": "question_asked", "request_id": "r1", "questions": [question]}));
}

/// Every kind of question that can take a yes, and words that are on the screen with it.
const ALL: [(&str, Asks); 4] = [
    ("No, and say what to do instead", |person| person.asks(None, "r1", "make test")),
    ("don't ask again for edits", edit),
    ("Rename it.", plan),
    ("Which one?", own_question),
];

/// Somebody at work who has written those words when the question comes.
fn writing(asks: Asks) -> Person {
    let mut person = Person::with_agents(0);
    person.size = (100, 40);
    person.types(WORDS);
    asks(&mut person);
    person.screen();
    person
}

/// What was sent: the words of prompts, and how many answers.
fn sent(person: &mut Person) -> (Vec<String>, usize) {
    let commands = person.sent();
    let count = commands.len();
    let prompt = |command: Command| match command {
        Command::Prompt { parts } => Some(format!("{parts:?}")),
        _ => None,
    };
    let prompts: Vec<String> = commands.into_iter().filter_map(prompt).collect();
    let answers = count - prompts.len();
    (prompts, answers)
}

fn drawn(person: &mut Person) -> Screen {
    let mut screen = Screen::new(person.size.0, person.size.1);
    person.app.draw(&mut screen);
    person.app.shown();
    screen
}

/// How these words are drawn: in what color, and how loud.
fn look_of(screen: &Screen, words: &str) -> impl PartialEq + std::fmt::Debug + use<> {
    let mut pieces = (0..screen.rows()).flat_map(|row| screen.pieces(row));
    pieces.find(|piece| piece.2.contains(words)).unwrap_or_else(|| panic!("no {words}\n{}", screen.text())).3
}

/// What stands before the cursor in its row.
fn before_cursor(screen: &Screen) -> String {
    let Some((col, row)) = screen.cursor else { return String::new() };
    let text = screen.text().lines().nth(row).unwrap().to_owned();
    text.chars().chain(std::iter::repeat(' ')).take(col).collect()
}

/// A number in the middle of a sentence, and the Enter at its end, after every pause there can be.
#[test]
fn no_pause_makes_an_answer_of_a_sentence() {
    for (words, asks) in ALL {
        for pause in [0, 600, 2_100, 5_000, 3_600_000] {
            let mut person = writing(asks);
            person.waits(pause);
            let screen = drawn(&mut person);
            assert!(before_cursor(&screen).ends_with(WORDS), "{words}: {:?}", before_cursor(&screen));
            person.types("2 and 3 of it, ");
            person.waits(pause);
            person.screen();
            let screen = person.types("1 y n");
            assert!(screen.contains("please do 2 and 3 of it, 1 y n"), "{words} {pause}: {screen}");
            assert!(screen.contains(words), "{words}: it still stands there\n{screen}");
            assert_eq!(sent(&mut person), (vec![], 0), "{words} {pause}");
            person.waits(pause);
            person.screen();
            person.press(Code::Enter);
            // The words go out, as they do while the agent works. One more Enter is no answer either.
            person.press(Code::Enter);
            let (prompts, answers) = sent(&mut person);
            assert_eq!((prompts.len(), answers), (1, 0), "{words} {pause}");
            assert!(prompts[0].contains("please do 2 and 3 of it, 1 y n"), "{prompts:?}");
            assert!(person.screen().contains(words), "{words}: {}", person.screen());
        }
    }
}

/// Nobody wonders where their sentence went: it stands where the draft was, and says what it waits for.
#[test]
fn what_was_sent_stands_below_the_question() {
    for (words, asks) in ALL {
        let mut person = writing(asks);
        person.types("step 2");
        person.press(Code::Enter);
        let screen = drawn(&mut person);
        let row = |screen: &Screen| {
            let text = screen.text();
            text.lines().find(|row| row.contains("please do step 2")).unwrap_or_default().trim().to_owned()
        };
        assert!(
            row(&screen).starts_with("Sent  ") && row(&screen).ends_with("waits for your answer"),
            "{words}"
        );
        assert_eq!(look_of(&screen, "please do step 2"), look_of(&screen, "Sent"), "{words}: it is grey");
        // The next sentence has its own row below it.
        let screen = person.types("and 3");
        assert!(
            screen.contains("please do step 2") && screen.contains("Draft       and 3"),
            "{words}: {screen}"
        );
        assert!(before_cursor(&drawn(&mut person)).ends_with("and 3"), "{words}");
    }
    let mut person = writing(|person| person.asks(None, "r1", "make test"));
    person.size = (40, 24);
    person.press(Code::Enter);
    assert!(person.screen().contains("please do"), "{}", person.screen());
}

/// What was sent takes one row more than a draft does, and in a low window none: what is asked needs them there.
#[test]
fn what_was_sent_takes_one_row() {
    let used = |person: &mut Person| {
        let screen = person.screen();
        let first = screen.lines().position(|row| row.contains("Run this command?"));
        let from = first.unwrap_or_else(|| panic!("{screen}"));
        let last = screen
            .lines()
            .position(|row| row.contains("Draft") || row.contains("↑ answer"))
            .unwrap_or_else(|| panic!("{screen}"));
        (last - from, screen)
    };
    for (size, more) in [((80, 24), 1), ((60, 18), 0), ((40, 14), 0)] {
        let mut person = writing(|person| person.asks(None, "r1", "make test"));
        person.size = size;
        let (before, _) = used(&mut person);
        person.press(Code::Enter);
        let (after, screen) = used(&mut person);
        assert!(after <= before + more, "{size:?}: {before} and then {after}\n{screen}");
        assert!(screen.contains("make test") && screen.contains("Yes, run it once"), "{size:?}\n{screen}");
    }
}

/// Of two messages none disappears from the screen: the row counts them and shows the last one.
#[test]
fn two_sent_messages_are_counted() {
    for size in [(100, 40), (60, 24)] {
        let mut person = writing(|person| person.asks(None, "r1", "make test"));
        person.size = size;
        person.press(Code::Enter);
        person.types("and then this");
        let screen = person.press(Code::Enter);
        assert!(screen.contains("2 messages, the last: and then this"), "{size:?}\n{screen}");
        assert!(!screen.contains("please do"), "{size:?}\n{screen}");
    }
}

/// Who looks something up beside a question with a command of their own comes back to answer it.
#[test]
fn a_command_of_ones_own_leaves_the_question_its_keys() {
    for (words, asks) in ALL {
        let mut person = Person::with_agents(0);
        asks(&mut person);
        person.screen();
        person.types("!ls lib");
        person.press(Code::Enter);
        assert_eq!(person.sent().len(), 1, "{words}: the command runs");
        person.waits(600);
        let screen = person.screen();
        assert!(!screen.contains("↑↓ answer"), "{words}: {screen}");
        person.press(Code::Char('1'));
        assert_eq!(sent(&mut person), (vec![], 1), "{words}: {}", person.screen());
    }
}

/// In the lowest window no row has room for the keys, and the draft says how to get to the question.
#[test]
fn the_smallest_window_says_how_to_answer() {
    for (_, asks) in ALL {
        let mut person = writing(asks);
        for size in [(40, 14), (60, 20), (80, 24)] {
            person.size = size;
            person.screen();
            let screen = drawn(&mut person);
            assert!(
                screen.text().contains("↑ answer") || screen.text().contains("↑↓ answer"),
                "{}",
                screen.text()
            );
            assert!(before_cursor(&screen).ends_with("please do "), "{}", screen.text());
        }
        person.size = (40, 14);
        person.press(Code::Up);
        person.waits(600);
        let screen = person.screen();
        assert!(!screen.contains("↑ answer") && screen.contains("please do"), "{screen}");
    }
}

/// Whoever has sent words goes on writing, also when the next ones begin with a number. Everybody sees that: the cursor
/// stands in the draft, and the row says how to answer.
#[test]
fn who_has_sent_words_goes_on_writing() {
    for (words, asks) in ALL {
        for pause in [600, 1_200, 60_000] {
            let mut person = writing(asks);
            person.types("step 1");
            person.press(Code::Enter);
            assert_eq!(sent(&mut person).0.len(), 1, "{words}");
            person.waits(pause);
            let screen = drawn(&mut person);
            assert!(before_cursor(&screen).ends_with("Draft       "), "{words}: {}", screen.text());
            assert!(screen.text().contains("↑↓ answer"), "{words}: {}", screen.text());
            assert!(!screen.text().contains("enter choose"), "{words}: {}", screen.text());
            let screen = person.types("2 more things, and 1 at the end");
            assert!(screen.contains("2 more things, and 1 at the end"), "{words}: {screen}");
            assert_eq!(sent(&mut person), (vec![], 0), "{words} {pause}");
            person.press(Code::Enter);
            assert_eq!(sent(&mut person).0.len(), 1, "{words}");
        }
        // An arrow goes to the question, and there is nothing that Esc could go back to.
        let mut person = writing(asks);
        person.press(Code::Enter);
        sent(&mut person);
        person.waits(3_000);
        person.press(Code::Up);
        let screen = person.screen();
        assert!(screen.contains("enter choose") && !screen.contains("esc back"), "{words}: {screen}");
        person.press(Code::Char('1'));
        assert_eq!(sent(&mut person), (vec![], 1), "{words}");
    }
}

/// The sentence that gave a yes: a whole one, Enter, and a second later one that begins with a 2. A plan and a question
/// of the model have a line of their own for words, so there the first one is the answer, in words. Esc is still a no.
#[test]
fn a_sentence_after_enter_is_no_answer() {
    for (words, asks) in ALL {
        let mut person = Person::with_agents(0);
        asks(&mut person);
        person.screen();
        person.waits(1_000);
        person.screen();
        person.types("then do step 2 and 3 of the list");
        person.press(Code::Enter);
        person.waits(1_200);
        person.screen();
        let screen = person.types("2 more things, and 1 at the end");
        let commands = person.sent();
        let all = format!("{commands:?}");
        assert!(commands.len() == 1 && all.contains("then do step 2 and 3 of the list"), "{words}: {all}");
        assert!(!all.contains("Allow") && !all.contains("Approve"), "{words}: {all}");
        assert!(screen.contains("2 more things, and 1 at the end"), "{words}: {screen}");
    }
    for asks in [edit, own_question] {
        let mut person = writing(asks);
        person.press(Code::Enter);
        sent(&mut person);
        person.waits(1_200);
        person.press(Code::Escape);
        assert_eq!(sent(&mut person), (vec![], 1));
    }
}

/// Somebody who has sent words and wants to answer then is told how, and nothing of theirs goes to the agent instead.
#[test]
fn an_answer_in_the_wrong_place_is_no_message() {
    for (words, asks) in ALL {
        let mut person = writing(asks);
        person.press(Code::Enter);
        sent(&mut person);
        person.waits(3_000);
        let screen = person.press(Code::Enter);
        assert!(screen.contains("↑ goes to the question"), "{words}: {screen}");
        for answer in ["1", "y", "No"] {
            person.types(answer);
            let screen = person.press(Code::Enter);
            assert!(
                screen.contains("↑ goes to the question    enter sends this as a message"),
                "{words}: {screen}"
            );
            assert!(screen.contains(&format!("Draft       {answer}")), "{words}: {screen}");
            assert_eq!(sent(&mut person), (vec![], 0), "{words}: {answer}");
            (0..2).for_each(|_| drop(person.press(Code::Backspace)));
        }
        // Who means it as a message presses it once more.
        person.types("1");
        person.press(Code::Enter);
        person.press(Code::Enter);
        assert_eq!((sent(&mut person).0.len(), sent(&mut person).1), (1, 0), "{words}");
    }
}

/// The next question is a new one, so its keys count with nothing in the prompt.
#[test]
fn words_to_one_question_say_nothing_about_the_next() {
    let mut person = writing(|person| person.asks(None, "r1", "make test"));
    person.press(Code::Enter);
    person.sees(
        None,
        json!({"type": "permission_resolved", "request_id": "r1", "allowed": false, "by": "hook"}),
    );
    sent(&mut person);
    person.waits(3_000);
    person.asks(None, "r2", "make build");
    person.screen();
    person.waits(3_000);
    person.screen();
    person.press(Code::Char('1'));
    assert_eq!(sent(&mut person), (vec![], 1));
}

/// Whoever has written a moment before a question comes is most likely still writing, and the next sentence may begin
/// with a 2. What counts is the moment the question comes, so nothing changes under anybody's eyes later.
#[test]
fn a_question_that_comes_between_two_sentences_waits() {
    for (words, asks) in ALL {
        for (pause, sends) in [(0, true), (1_000, true), (2_500, true), (1_000, false)] {
            let mut person = Person::with_agents(0);
            person.types("then the rest");
            if sends {
                person.press(Code::Enter);
            } else {
                // Written and taken away again, to say it better.
                person.ctrl('u');
            }
            assert_eq!(sent(&mut person).0.len(), usize::from(sends), "{words}");
            person.waits(pause);
            asks(&mut person);
            for later in [900, 60_000] {
                person.waits(later);
                let screen = drawn(&mut person);
                assert!(before_cursor(&screen).ends_with("Draft       "), "{words}: {}", screen.text());
                assert!(screen.text().contains("↑↓ answer"), "{words}: {}", screen.text());
            }
            let screen = person.types("2 more things");
            assert!(screen.contains("2 more things"), "{words} {pause}: {screen}");
            assert_eq!(sent(&mut person), (vec![], 0), "{words} {pause}");
            person.ctrl('u');
            person.press(Code::Up);
            person.waits(600);
            person.screen();
            person.press(Code::Char('1'));
            assert_eq!(sent(&mut person), (vec![], 1), "{words} {pause}: an arrow goes to it");
        }
    }
}

/// Everybody else waits for the question and presses 1 as ever: who wrote a while ago, who sent the prompt that began
/// the work, who has run a command, and who has just answered another question.
#[test]
fn who_waits_for_a_question_has_its_keys_at_once() {
    let answers = |person: &mut Person, why: &str| {
        person.screen();
        person.waits(600);
        let screen = person.screen();
        assert!(!screen.contains("↑↓ answer"), "{why}: {screen}");
        person.press(Code::Char('1'));
        assert_eq!(sent(person), (vec![], 1), "{why}: {}", person.screen());
    };
    for (words, asks) in ALL {
        let mut person = Person::with_agents(0);
        person.types("then the rest");
        person.press(Code::Enter);
        person.waits(3_000);
        sent(&mut person);
        asks(&mut person);
        answers(&mut person, words);

        let mut person = Person::with_agents(0);
        person.types("/status");
        person.press(Code::Enter);
        person.press(Code::Escape);
        asks(&mut person);
        person.sent();
        answers(&mut person, words);

        for pasted in [false, true] {
            let mut person = Person::new();
            if pasted {
                person.app.input(Input::Paste("run the tests".to_owned()));
            } else {
                person.types("run the tests");
            }
            person.press(Code::Enter);
            assert_eq!(sent(&mut person).0.len(), 1, "{words}");
            person.sees(None, json!({"type": "turn_started", "turn": 1}));
            person.waits(1_000);
            asks(&mut person);
            answers(&mut person, words);
        }
    }
    let mut person = Person::with_agents(0);
    person.types("then the rest");
    person.press(Code::Enter);
    person.asks(None, "r1", "make test");
    person.screen();
    person.press(Code::Up);
    person.waits(600);
    person.screen();
    person.press(Code::Char('1'));
    assert_eq!(sent(&mut person).1, 1);
    person.asks(None, "r2", "make build");
    answers(&mut person, "the next one");
}

/// With nothing in the prompt a question is answered as ever, and who has just begun to type gives no yes.
#[test]
fn with_an_empty_prompt_the_keys_are_for_the_question() {
    for (words, asks) in ALL {
        let mut person = Person::with_agents(0);
        asks(&mut person);
        person.screen();
        person.types("2 files");
        assert_eq!(sent(&mut person), (vec![], 0), "{words}: too early");
        assert!(person.screen().contains("2 files"), "{words}: {}", person.screen());
        let mut person = Person::with_agents(0);
        asks(&mut person);
        person.screen();
        person.waits(600);
        person.screen();
        person.press(Code::Char('1'));
        assert_eq!(sent(&mut person), (vec![], 1), "{words}");
    }
}

/// An arrow goes to the question, and everybody sees it: its keys stand there, the draft is grey and the cursor is
/// gone from it. After the answer the draft is as it was.
#[test]
fn an_arrow_goes_to_the_question() {
    for (words, asks) in ALL {
        for arrow in [Code::Up, Code::Down] {
            let mut person = writing(asks);
            person.waits(3_000);
            let screen = drawn(&mut person);
            assert!(screen.text().contains("↑↓ answer    enter send"), "{words}: {}", screen.text());
            assert_ne!(look_of(&screen, "please do"), look_of(&screen, "Draft"), "{words}");
            person.press(arrow);
            let screen = drawn(&mut person);
            assert_eq!(look_of(&screen, "please do"), look_of(&screen, "Draft"), "{words}: it is grey");
            assert!(!before_cursor(&screen).contains("please do"), "{words}");
            assert!(screen.text().contains("enter choose    esc back"), "{words}: {}", screen.text());
            person.press(Code::Enter);
            assert_eq!(sent(&mut person), (vec![], 1), "{words}");
            person.sees(
                None,
                json!({"type": "permission_resolved", "request_id": "r1", "allowed": true, "by": "person"}),
            );
            let screen = person.types("it");
            assert!(screen.contains("please do it"), "{words}: {screen}");
            assert!(before_cursor(&drawn(&mut person)).ends_with("please do it"), "{words}");
        }
        // Its numbers count there, too.
        let mut person = writing(asks);
        person.waits(3_000);
        person.press(Code::Up);
        person.press(Code::Char('1'));
        assert_eq!(sent(&mut person), (vec![], 1), "{words}");
    }
}

/// Esc goes back to the words, and says no only when it is pressed once more.
#[test]
fn esc_goes_back_to_the_words() {
    for (words, asks) in ALL {
        let mut person = writing(asks);
        person.waits(3_000);
        person.press(Code::Up);
        person.press(Code::Escape);
        assert_eq!(sent(&mut person), (vec![], 0), "{words}: no answer");
        let screen = drawn(&mut person);
        assert!(before_cursor(&screen).ends_with(WORDS), "{words}: {}", screen.text());
        person.waits(3_000);
        person.press(Code::Enter);
        let (prompts, answers) = sent(&mut person);
        assert_eq!((prompts.len(), answers), (1, 0), "{words}");
    }
    let mut person = writing(|person| person.asks(None, "r1", "make test"));
    person.press(Code::Escape);
    assert_eq!(sent(&mut person).1, 1, "without having gone there it is a no, as ever");
}

/// Somebody moves in their text when the question comes up under the key. What they press next is no answer yet.
#[test]
fn an_arrow_that_was_for_the_words_gives_nothing_away() {
    for (words, asks) in ALL {
        let mut person = writing(asks);
        person.press(Code::Up);
        person.press(Code::Enter);
        person.press(Code::Char('1'));
        assert_eq!(sent(&mut person), (vec![], 0), "{words}");
        assert!(person.screen().contains("please do") && !person.screen().contains("please do 1"), "{words}");
    }
}

/// A letter while the question has the keyboard goes on with the sentence, and takes the keyboard along.
#[test]
fn a_letter_goes_back_to_writing() {
    let mut person = writing(|person| person.asks(None, "r1", "make test"));
    person.waits(3_000);
    person.press(Code::Up);
    person.types("the 2nd one");
    person.waits(3_000);
    person.screen();
    let screen = person.types(" and 1 more");
    assert!(screen.contains("please do the 2nd one and 1 more"), "{screen}");
    assert_eq!(sent(&mut person), (vec![], 0));
}

/// The next question is a new one: the words have the keyboard again, and the Enter of somebody who was quick neither
/// answers it nor sends half a sentence.
#[test]
fn each_question_is_gone_to() {
    let mut person = writing(edit);
    person.sees(
        None,
        json!({"type": "permission_requested", "request_id": "r2", "reason": "this mode asks",
            "call": {"id": "c2", "name": "Edit", "arguments": "{}"}, "by_mode": true,
            "access": {"kind": "write", "paths": ["/work/shop/two.txt"]}}),
    );
    person.waits(3_000);
    person.screen();
    person.press(Code::Up);
    person.press(Code::Enter);
    assert_eq!(sent(&mut person), (vec![], 1));
    person.press(Code::Enter);
    assert_eq!(sent(&mut person), (vec![], 0));
    person.waits(3_000);
    let screen = person.types("2 more");
    assert!(screen.contains("two.txt") && screen.contains("please do 2 more"), "{screen}");
    assert_eq!(sent(&mut person), (vec![], 0));
}

/// A click on an answer is one, whatever stands in the prompt.
#[test]
fn a_click_is_an_answer() {
    let mut person = writing(|person| person.asks(None, "r1", "make test"));
    person.waits(3_000);
    for _ in 0..2 {
        let screen = person.screen();
        let row = screen.lines().position(|row| row.contains("Yes, run it once")).unwrap();
        for kind in [MouseKind::Press, MouseKind::Release] {
            person.app.input(Input::Mouse(Mouse { kind, col: 14, row }));
        }
        person.waits(2_000);
    }
    assert_eq!(person.sent(), allowed("r1"));
}

/// A command can't open its page under a question, so it waits. A new line is one, and a paste goes to the words.
#[test]
fn what_else_is_written_beside_a_question() {
    let mut person = Person::with_agents(0);
    person.types("/model");
    person.press(Code::Escape);
    person.asks(None, "r1", "make test");
    person.screen();
    person.waits(3_000);
    let screen = person.press(Code::Enter);
    assert!(screen.contains("Answer the question first") && screen.contains("/model"), "{screen}");
    assert_eq!(sent(&mut person), (vec![], 0));

    let mut person = writing(own_question);
    person.waits(3_000);
    person.app.input(Input::Paste("the blue one".into()));
    person.press(Key { shift: true, ..Key::new(Code::Enter) });
    person.types("2");
    assert_eq!(sent(&mut person), (vec![], 0));
    person.press(Code::Enter);
    let (prompts, answers) = sent(&mut person);
    assert!(answers == 0 && prompts[0].contains("please do the blue one\\n2"), "{prompts:?}");
}

/// The offers of the program itself, such as the one to take over and the one to undo.
#[test]
fn a_panel_takes_no_answer_from_a_sentence_either() {
    for (session, kind) in [("takeover", "takeover_found"), ("undo", "rewind_planned")] {
        let path = format!("{}/tests/sessions/{session}.jsonl", env!("CARGO_MANIFEST_DIR"));
        let text = std::fs::read_to_string(path).unwrap();
        let offer = text.lines().find(|line| line.contains(kind)).unwrap().to_owned();
        let begin = || {
            let mut person = Person::new();
            person.size = (100, 40);
            person.types("do step");
            person.app.event(serde_json::from_str::<Event>(&offer).unwrap());
            person.screen();
            person.waits(5_000);
            let screen = person.screen();
            assert!(screen.contains("↑↓ answer"), "{session}: {screen}");
            person
        };
        // The one to undo has the place of the prompt, and nobody sends words they can't see.
        let mut person = begin();
        let can_be_seen = person.screen().marks("do step");
        person.press(Code::Enter);
        let (prompts, answers) = sent(&mut person);
        assert_eq!((prompts.len(), answers), (usize::from(can_be_seen), 0), "{session}");
        assert_eq!(can_be_seen, session == "takeover");
        let mut person = begin();
        person.types(" 1 and 2");
        assert_eq!(sent(&mut person), (vec![], 0), "{session}");
        assert!(person.screen().contains("do step 1 and 2"), "{session}: {}", person.screen());
        if session == "takeover" {
            let mut person = begin();
            person.press(Code::Enter);
            sent(&mut person);
            person.waits(1_500);
            person.screen();
            person.types("2 more");
            assert_eq!(sent(&mut person), (vec![], 0), "{session}: {}", person.screen());
        }
        let mut person = begin();
        person.press(Code::Up);
        assert!(person.screen().contains("enter choose"), "{session}: {}", person.screen());
        person.press(Code::Enter);
        assert_eq!(sent(&mut person), (vec![], 1), "{session}");
    }
}
