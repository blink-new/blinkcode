//! To whom the words in the prompt belong: each conversation has a prompt of its own, and nothing goes out that
//! nobody sent.

#![allow(clippy::unwrap_used, reason = "a test that can't find its rows should fail")]

mod support;

use blinkcode_protocol::{Command, Part};
use blinkcode_testkit::look::Marks as _;
use blinkcode_tui::{Choice, Code, Effect, Input, Key, Model, SessionReply, SessionWish};
use serde_json::json;
use support::*;

/// What went to the main agent, as text.
fn prompts(person: &mut Person) -> Vec<String> {
    let words = |part: Part| if let Part::Text { text } = part { text } else { String::new() };
    let prompt = |command| match command {
        Command::Prompt { parts } => parts.into_iter().map(words).collect(),
        other => format!("{other:?}"),
    };
    person.sent().into_iter().map(prompt).collect()
}

fn ends(person: &mut Person, outcome: &str) -> String {
    person.sees(None, json!({"type": "turn_finished", "turn": 1, "outcome": outcome, "duration_ms": 900}));
    person.screen()
}

/// From the main conversation into that of the first agent.
fn goes_to_agent(person: &mut Person) -> String {
    person.ctrl('t');
    person.press(Code::Enter)
}

/// TUI-267: whatever is being written when the work stops, a queued prompt never goes out by itself after that,
/// and it isn't lost.
#[test]
fn nothing_goes_out_by_itself_after_a_stop() {
    for outcome in ["interrupted", "failed", "done"] {
        let mut person = Person::with_agents(0);
        person.types("delete the old one");
        person.press(Code::Tab);
        person.types("wait, wh");
        person.press(Code::Escape);
        assert_eq!(person.sent(), [Command::Interrupt]);
        // It may have been done just then. Somebody wanted it to stop all the same.
        let screen = ends(&mut person, outcome);
        assert!(screen.marks("wait, wh") && !screen.contains("Next   "), "{outcome}: {screen}");
        assert_eq!(prompts(&mut person), Vec::<String>::new(), "{outcome}");
        person.types("y that one?");
        person.press(Code::Enter);
        assert_eq!(prompts(&mut person), ["wait, why that one?"], "{outcome}");
        person.sees(None, json!({"type": "turn_started", "turn": 2}));
        ends(&mut person, "done");
        assert_eq!(prompts(&mut person), Vec::<String>::new(), "{outcome}");
        assert!(person.ctrl('s').marks("delete the old one"), "{outcome}: {}", person.screen());
    }
}

/// An agent has one turn, so nothing can wait for its next one. What waits for the main agent is neither shown
/// nor taken back in the conversation of another.
#[test]
fn a_queued_prompt_belongs_to_the_main_agent() {
    let mut person = Person::with_agents(1);
    person.types("then run the tests");
    assert!(person.press(Code::Tab).contains("Next        then run the tests"));
    let screen = goes_to_agent(&mut person);
    assert!(!screen.contains("then run the tests"), "{screen}");
    person.types("be brief");
    let screen = person.press(Code::Tab);
    assert!(screen.marks("be brief") && screen.contains("enter send now"), "{screen}");
    person.press(Code::Enter);
    assert_eq!(person.sent(), [Command::AgentMessage { agent_id: "a1".into(), text: "be brief".into() }]);
    person.press(Code::Up);
    ends(&mut person, "done");
    assert_eq!(prompts(&mut person), ["then run the tests"]);
}

/// Whatever lies over a draft when somebody looks at another agent, the draft stays in its own conversation and
/// is there again afterwards.
#[test]
fn a_draft_never_gets_into_the_conversation_of_another_agent() {
    type Cover = fn(&mut Person);
    let covers: [(&str, Cover, &[Code]); 4] = [
        ("nothing", |_| {}, &[]),
        ("a command", |person| drop(person.ctrl('p')), &[Code::Escape]),
        ("an earlier prompt", |person| drop(person.press(Code::Up)), &[Code::Down]),
        ("the history", |person| drop(person.ctrl('r')), &[]),
    ];
    for (what, cover, back) in covers {
        let mut person = Person::with_agents(1);
        person.types("an earlier one");
        person.press(Code::Enter);
        person.sent();
        person.types("for the main one");
        cover(&mut person);
        goes_to_agent(&mut person);
        let screen = person.press(Code::Down);
        assert!(!screen.contains("for the main one"), "{what}: {screen}");
        person.press(Code::Escape);
        back.iter().for_each(|key| drop(person.press(*key)));
        assert!(person.screen().marks("for the main one"), "{what}: {}", person.screen());
        person.press(Code::Enter);
        assert_eq!(prompts(&mut person), ["for the main one"], "{what}");
    }
}

/// A look at another agent in the middle of a command makes no message of it.
#[test]
fn half_a_command_is_still_one_afterwards() {
    let mut person = Person::with_agents(1);
    person.types("/compa");
    goes_to_agent(&mut person);
    person.press(Code::Escape);
    person.types("ct");
    person.press(Code::Enter);
    assert!(matches!(person.sent()[..], [Command::Compact { .. }]), "{}", person.screen());
}

/// A prompt that the main agent never read, and what was written to its plan, come back to its own prompt, also
/// while another conversation is on the screen.
#[test]
fn what_comes_back_goes_to_the_agent_it_was_for() {
    let mut person = Person::with_agents(1);
    goes_to_agent(&mut person);
    person.types("half a w");
    let part = json!({"type": "text", "text": "delete the old tests"});
    person.sees(None, json!({"type": "prompts_returned", "prompts": [[part]]}));
    assert!(person.screen().marks("half a w") && !person.screen().contains("delete"), "{}", person.screen());
    person.ctrl('u');
    assert!(person.press(Code::Escape).marks("delete the old tests"), "{}", person.screen());

    let mut person = Person::with_agents(1);
    goes_to_agent(&mut person);
    person.sees(None, json!({"type": "plan_proposed", "request_id": "p", "plan": "1. Rename it."}));
    person.screen();
    person.waits(1_000);
    person.press(Code::Char('3'));
    person.types("not that file");
    assert!(!person.press(Code::Escape).contains("not that file"), "{}", person.screen());
    assert!(person.press(Code::Escape).marks("not that file"), "{}", person.screen());
}

/// The words of a hook come from outside: a backtick in them is one, on the first screen and later, and also in plain lines.
#[test]
fn a_refusal_keeps_its_backticks() {
    let reason = "A hook did not let this through: use `git push` and not `git push --force`";
    let back = json!({"type": "prompts_returned", "prompts": [[{"type": "text", "text": "push it"}]], "reason": reason});
    for has_begun in [false, true] {
        let mut person = if has_begun { Person::with_agents(0) } else { Person::new() };
        person.size = (120, 30);
        if !has_begun {
            person.sees(None, json!({"type": "turn_started", "turn": 1}));
        }
        person.sees(None, back.clone());
        assert!(person.screen().contains(reason), "{has_begun}: {}", person.screen());
        person.turn_ends();
        person.waits(60_000);
        assert!(person.screen().contains(reason), "{has_begun}: {}", person.screen());
    }
}

/// 2C16: what a hook refused is a warning, it stays while the person mends the prompt, and goes with the next one.
#[test]
fn a_refused_prompt_says_why_until_the_next_one() {
    let mut person = Person::new();
    let warnings = |person: &mut Person| {
        let mut screen = blinkcode_tui::Screen::new(90, 24);
        person.app.draw(&mut screen);
        let pieces = (0..24).flat_map(|row| screen.pieces(row));
        let is_warning = |(_, _, words, style): &(usize, usize, String, _)| {
            words.contains("not today") && format!("{style:?}").contains("Warn")
        };
        pieces.filter(is_warning).count()
    };
    for has_begun in [false, true] {
        let part = json!({"type": "text", "text": "drop the table"});
        let reason = "A hook did not let this through: not today";
        person.sees(None, json!({"type": "turn_started", "turn": 1}));
        person.sees(None, json!({"type": "prompts_returned", "prompts": [[part]], "reason": reason}));
        person.turn_ends();
        assert_eq!(warnings(&mut person), 1, "{has_begun}: {}", person.screen());
        person.waits(60_000);
        person.types(" now");
        assert!(person.screen().marks("drop the table now"), "{}", person.screen());
        assert_eq!(warnings(&mut person), 1, "{has_begun}: {}", person.screen());
        person.ctrl('u');
        person.sees(None, json!({"type": "turn_started", "turn": 2}));
        person.sees(None, message("user", "look at the table"));
        assert!(!person.screen().contains("not today"), "{}", person.screen());
        person.turn_ends();
        assert!(!person.screen().contains("not today"), "{}", person.screen());
    }
}

/// The same for a message to an agent beside the main one: the reason stands in its conversation, and in no other for
/// longer than it takes to read it. Signs in it are the hook's own, wherever it is said.
#[test]
fn a_refused_message_says_why_in_its_own_conversation() {
    let mut person = Person::with_agents(1);
    person.turn_ends();
    goes_to_agent(&mut person);
    person.types("drop the table");
    person.press(Code::Enter);
    person.press(Code::Escape);
    let part = json!({"type": "text", "text": "drop the table"});
    let reason = "A hook did not let this through: `not` today";
    person.sees(Some("a1"), json!({"type": "prompts_returned", "prompts": [[part]], "reason": reason}));
    assert!(person.screen().contains(reason), "{}", person.screen());
    person.waits(60_000);
    assert!(!person.screen().contains("today"), "{}", person.screen());
    person.sees(None, json!({"type": "agent_finished", "id": "a1", "ok": true, "summary": "x"}));
    let screen = goes_to_agent(&mut person);
    assert!(screen.contains(reason) && screen.marks("drop the table"), "{screen}");
    person.sees(Some("a1"), message("user", "look at the table"));
    assert!(!person.screen().contains("today"), "{}", person.screen());
}

/// Ctrl+C closes the search in the earlier prompts, and what was being written is there again.
#[test]
fn a_draft_comes_back_from_the_history() {
    let mut person = Person::with_agents(0);
    person.types("an earlier one");
    person.press(Code::Enter);
    person.sent();
    person.types("half a tho");
    person.ctrl('r');
    person.types("earl");
    assert!(person.ctrl('c').marks("half a tho"), "{}", person.screen());
    assert_eq!(person.sent(), []);
}

/// The number of the newest question that a list has asked.
fn asked(person: &mut Person) -> u64 {
    let number = |effect| match effect {
        Effect::FindSessions { asked, .. } | Effect::FindFiles { asked, .. } => Some(asked),
        _ => None,
    };
    person.app.take_effects().into_iter().rev().find_map(number).unwrap()
}

fn session(id: &str, title: &str) -> Choice {
    Choice { value: id.into(), label: Some(title.into()), ..Choice::default() }
}

/// The sessions that were opened.
fn opened(person: &mut Person) -> Vec<SessionWish> {
    let wish = |effect| if let Effect::Session(wish) = effect { Some(wish) } else { None };
    person.app.take_effects().into_iter().filter_map(wish).collect()
}

/// Enter right behind the last letter: what the list still shows was found for other words. It waits for those
/// that fit, and another key takes it back.
#[test]
fn enter_takes_only_what_fits_the_words() {
    let looks = || {
        let mut person = Person::new();
        person.types("/resume ");
        let first = asked(&mut person);
        person.app.found_sessions(first, vec![session("ses_a", "alpha"), session("ses_b", "beta")]);
        person.types("bet");
        let second = asked(&mut person);
        (person, second)
    };
    for key in [Code::Enter, Code::Tab] {
        let (mut person, second) = looks();
        person.press(key);
        assert_eq!(opened(&mut person), [], "{key:?}");
        person.app.found_sessions(second, vec![session("ses_b", "beta")]);
        if key == Code::Tab {
            assert!(person.screen().marks("/resume ses_b"), "{}", person.screen());
            person.press(Code::Enter);
        }
        assert_eq!(opened(&mut person), [SessionWish::Open("ses_b".into())], "{key:?}");
    }
    // Marked by hand in the old list, and gone from the new one.
    let (mut person, second) = looks();
    for key in [Code::Down, Code::Up, Code::Enter] {
        person.press(key);
    }
    person.app.found_sessions(second, vec![session("ses_b", "beta")]);
    assert_eq!(opened(&mut person), []);
    let (mut person, second) = looks();
    person.press(Code::Enter);
    person.press(Code::Backspace);
    person.app.found_sessions(second, vec![session("ses_b", "beta")]);
    assert_eq!(opened(&mut person), []);
}

/// Enter that waits for its list, and somebody who writes on. What they write is for what comes next: it is in
/// sight, and neither looked for nor sent with the command.
#[test]
fn what_is_written_behind_an_enter_that_waits_is_for_what_comes_next() {
    // A session.
    let mut person = Person::new();
    person.types("/resume bet");
    let number = asked(&mut person);
    person.press(Code::Enter);
    assert!(person.types("my next wordz").contains("my next wordz"), "{}", person.screen());
    person.press(Code::Backspace);
    person.types("s");
    // It isn't sent before the other session is there, and least of all to this one.
    assert!(person.press(Code::Enter).contains("my next words"), "{}", person.screen());
    person.app.input(Input::Paste(" and\nmore".into()));
    assert!(person.app.take_effects().is_empty(), "nothing else is looked for");
    person.app.found_sessions(number, vec![session("ses_b", "beta")]);
    assert_eq!(opened(&mut person), [SessionWish::Open("ses_b".into())]);
    let screen = person.screen();
    assert!(screen.marks("my next words and") && screen.contains("more"), "{screen}");
    assert!(!screen.contains("/resume") && person.sent().is_empty(), "{screen}");
    person.app.session_replied(Ok(SessionReply::Go("ses_b".into())));
    assert_eq!(person.sent(), [Command::Shutdown], "the prompt goes along");
    assert!(person.screen().marks("my next words and"), "{}", person.screen());

    // A model. What comes next can be a command too.
    for (next, is_command) in [("say hello", false), ("/clear", true)] {
        let mut person = Person::new();
        person.types("/model pear");
        person.press(Code::Enter);
        person.types(next);
        let model = Model { id: "d/pear".into(), name: "Pear Two".into(), ..Model::default() };
        let choice = Choice { value: "d/pear".into(), model: Some(model), ..Choice::default() };
        person.app.set_models(vec![choice], false);
        let sent = format!("{:?}", person.sent());
        assert!(sent.contains("d/pear") && !sent.contains(next), "{sent}");
        assert!(person.screen().marks(next), "{}", person.screen());
        person.press(Code::Enter);
        let sent = person.sent();
        let is_prompt =
            matches!(&sent[..], [Command::Prompt { parts }] if format!("{parts:?}").contains(next));
        assert_eq!(is_prompt, !is_command, "{sent:?}");
    }

    // A new line is one of its letters, with each of its keys.
    let held = |ctrl, alt, shift, code| Key { ctrl, alt, shift, ..Key::new(code) };
    for key in [
        held(false, false, true, Code::Enter),
        held(false, true, false, Code::Enter),
        held(true, false, false, Code::Char('j')),
        Key::new(Code::Enter),
    ] {
        let mut person = Person::new();
        person.types("/model pear");
        person.press(Code::Enter);
        person.types(if key == Key::new(Code::Enter) { "one\\" } else { "one" });
        person.press(key);
        person.types("two");
        let model = Model { id: "d/pear".into(), name: "Pear Two".into(), ..Model::default() };
        let choice = Choice { value: "d/pear".into(), model: Some(model), ..Choice::default() };
        person.app.set_models(vec![choice], false);
        person.sent();
        person.press(Code::Enter);
        assert_eq!(prompts(&mut person), ["one\ntwo"], "{key:?}");
    }

    // A file, in the middle of a sentence.
    let mut person = Person::new();
    person.types("read  first");
    (0.." first".len()).for_each(|_| drop(person.press(Code::Left)));
    person.types("@mai");
    let number = asked(&mut person);
    person.press(Code::Enter);
    person.types("and its test");
    person.app.found(number, vec!["main.rs".into()], true);
    assert!(person.screen().marks("read @main.rs and its test first"), "{}", person.screen());
    assert!(person.sent().is_empty());
}

/// Esc takes back the Enter that waits and what was written behind it. The line is as it was, and so is its list.
#[test]
fn esc_takes_back_an_enter_that_waits() {
    for words in ["", "my next words"] {
        let mut person = Person::new();
        person.types("/resume bet");
        let number = asked(&mut person);
        person.press(Code::Enter);
        person.types(words);
        let screen = person.press(Code::Escape);
        assert!(screen.marks("/resume bet"), "{screen}");
        person.app.found_sessions(number, vec![session("ses_b", "beta")]);
        assert!(
            person.screen().marks("/resume bet") && person.screen().contains("beta"),
            "{}",
            person.screen()
        );
        assert_eq!(opened(&mut person), []);
        // It can be brought back, as all that is cut.
        if !words.is_empty() {
            person.ctrl('_');
            assert!(person.screen().contains("my next words"), "{}", person.screen());
        }
    }
}

/// Nothing in the list fits what stood there at Enter. A command goes out as it was typed, because the list doesn't
/// know every name: not that of the session on the screen, and no id. The words behind it stay, whatever comes of it. In
/// a sentence nothing is sent, and all that was written is in the line.
#[test]
fn nothing_that_was_written_goes_when_nothing_fits() {
    // A name, and an id.
    for name in ["bet", "ses_01kdq3"] {
        let mut person = Person::new();
        person.types(&format!("/resume {name}"));
        let number = asked(&mut person);
        person.press(Code::Enter);
        person.types("my next words");
        person.app.found_sessions(number, Vec::new());
        assert_eq!(opened(&mut person), [SessionWish::Open(name.into())]);
        person.app.session_replied(Err(format!("No session is called “{name}”")));
        let screen = person.screen();
        assert!(screen.marks("my next words") && !screen.contains("/resume"), "{screen}");
    }

    // Without a name the one on top is meant. There is none in an empty list, so nothing is opened.
    for (sessions, opens) in [
        (vec![session("ses_a", "alpha"), session("ses_b", "beta")], vec![SessionWish::Open("ses_a".into())]),
        (Vec::new(), Vec::new()),
    ] {
        let mut person = Person::new();
        person.types("/resume ");
        let number = asked(&mut person);
        person.press(Code::Enter);
        person.types("my next words");
        person.app.found_sessions(number, sessions);
        assert_eq!(opened(&mut person), opens);
        let line = if opens.is_empty() { "/resume my next words" } else { "my next words" };
        assert!(person.screen().marks(line) && person.sent().is_empty(), "{}", person.screen());
    }

    let mut person = Person::new();
    person.types("/model zzz");
    person.press(Code::Enter);
    person.types("my next words");
    person.app.set_models(Vec::new(), false);
    assert_eq!(person.sent(), [Command::SetModel { model: "zzz".into() }]);
    assert!(person.screen().marks("my next words"), "{}", person.screen());

    // A name that is asked about once stays in the line, and so do the words behind it.
    let mut person = Person::new();
    person.sees(None, json!({"type": "model_changed", "model": "coder"}));
    person.types("/model zzz");
    person.press(Code::Enter);
    person.types("my next words");
    let model = Model { id: "work:coder".into(), name: "Coder".into(), ..Model::default() };
    let choice = Choice { value: "work:coder".into(), model: Some(model), ..Choice::default() };
    person.app.set_models(vec![choice], false);
    assert_eq!(person.sent(), []);
    let screen = person.screen();
    assert!(screen.contains("zzz") && screen.contains("my next words"), "{screen}");

    let mut person = Person::new();
    person.types("ask @bob");
    let number = asked(&mut person);
    person.press(Code::Enter);
    person.types(" about it");
    person.app.found(number, Vec::new(), true);
    assert!(person.sent().is_empty());
    assert!(person.screen().marks("ask @bob about it"), "{}", person.screen());

    // Another key takes the Enter back, and the words stay, also when one of them begins a list of its own.
    for key in [Code::Down, Code::Left, Code::Delete] {
        let mut person = Person::new();
        person.types("ask @mai");
        let number = asked(&mut person);
        person.press(Code::Enter);
        person.types(" and @lib");
        person.press(key);
        person.app.found(number, vec!["main.rs".into()], true);
        assert!(person.screen().marks("ask @mai and @lib"), "{key:?}: {}", person.screen());
        assert!(person.sent().is_empty(), "{key:?}");
    }
    let mut person = Person::new();
    person.types("/resume bet");
    let number = asked(&mut person);
    person.press(Code::Enter);
    person.types("my next words");
    person.press(Code::Down);
    person.app.found_sessions(number, vec![session("ses_b", "beta")]);
    person.press(Code::Enter);
    assert!(person.screen().marks("/resume betmy next words"), "{}", person.screen());
    assert_eq!(opened(&mut person), []);
}

/// A name that no session has: the line went away with its answer, and Up brings it back.
#[test]
fn a_line_that_opened_nothing_can_be_brought_back() {
    let mut person = Person::new();
    person.types("/resume nobody has this");
    let number = asked(&mut person);
    person.app.found_sessions(number, Vec::new());
    person.press(Code::Enter);
    assert_eq!(opened(&mut person), [SessionWish::Open("nobody has this".into())]);
    person.app.session_replied(Err("No session is called “nobody has this”".into()));
    assert!(person.press(Code::Up).marks("/resume nobody has this"), "{}", person.screen());
}

/// The same for the files behind an `@`.
#[test]
fn enter_takes_only_the_file_that_was_looked_for() {
    let mut person = Person::new();
    person.types("read @ma");
    let first = asked(&mut person);
    person.app.found(first, vec!["map.txt".into(), "main.rs".into()], true);
    person.types("i");
    let second = asked(&mut person);
    let screen = person.press(Code::Enter);
    assert!(screen.marks("read @mai") && person.sent().is_empty(), "{screen}");
    person.app.found(second, vec!["main.rs".into()], true);
    assert!(person.screen().marks("read @main.rs"), "{}", person.screen());
    assert_eq!(person.sent(), []);
}

/// The way into another session takes a moment. Whatever was begun in it goes on.
#[test]
fn another_session_never_interrupts_what_was_begun_since() {
    let own = |kind: &str| match kind {
        "begins" => json!({"type": "own_started", "id": "own1", "command": "make"}),
        _ => json!({"type": "own_finished", "id": "own1", "how": "ended", "exit_code": 0, "output": "",
            "duration_ms": 5}),
    };
    let mut person = Person::with_agents(0);
    person.sees(None, message("assistant", "Done."));
    person.turn_ends();
    person.types("/fork");
    person.press(Code::Enter);
    assert_eq!(opened(&mut person), [SessionWish::Fork]);
    person.sees(None, own("begins"));
    person.app.session_replied(Ok(SessionReply::Go("ses_2".into())));
    assert_eq!(person.sent(), []);
    assert!(person.screen().contains("Not now"), "{}", person.screen());
    person.sees(None, own("ends"));
    person.app.session_replied(Ok(SessionReply::Go("ses_2".into())));
    assert_eq!(person.sent(), [Command::Shutdown]);
}

/// A choice stops what ran when it was made, and nothing that began later: neither while the other session is looked
/// for, nor while the work here stops.
#[test]
fn a_choice_stops_only_what_ran_then() {
    let begins = |id: &str| json!({"type": "own_started", "id": id, "command": "make"});
    let ends = |id: &str| {
        json!({"type": "own_finished", "id": id, "how": "ended", "exit_code": 0, "output": "",
            "duration_ms": 5})
    };
    let go = || Ok(SessionReply::Go("ses_2".into()));
    let chooses = || {
        let mut person = Person::with_agents(0);
        person.sees(None, message("assistant", "Done."));
        person.turn_ends();
        person.sees(None, begins("own1"));
        person.types("/resume second");
        let number = asked(&mut person);
        person.app.found_sessions(number, vec![session("ses_2", "second")]);
        person.press(Code::Enter);
        assert_eq!(opened(&mut person), [SessionWish::Open("ses_2".into())]);
        assert_eq!(person.sent(), [], "nothing stops before the other one is found");
        person
    };
    let stop = |id: &str| Command::Stop { id: id.into() };

    let mut person = chooses();
    person.app.session_replied(go());
    assert_eq!(person.sent(), [stop("own1")]);
    person.sees(None, ends("own1"));
    assert_eq!(person.sent(), [Command::Shutdown]);

    let mut person = chooses();
    person.sees(None, begins("own2"));
    person.app.session_replied(go());
    assert_eq!(person.sent(), [], "the second one began after the choice, and the first one goes on with it");
    assert!(person.screen().contains("Not now"), "{}", person.screen());

    let mut person = chooses();
    person.app.session_replied(go());
    assert_eq!(person.sent(), [stop("own1")]);
    person.sees(None, begins("own2"));
    assert!(person.screen().contains("Not now"), "{}", person.screen());
    for id in ["own1", "own2"] {
        person.sees(None, ends(id));
    }
    assert_eq!(person.sent(), [], "it stays, and nobody is taken away later");
}

/// 2F10: Esc on a list that opened with one sign takes the sign away with it. What was typed behind it stays.
#[test]
fn esc_leaves_no_sign_behind() {
    let mut person = Person::new();
    for sign in ["@", "/"] {
        person.types(sign);
        person.press(Code::Escape);
        person.types("!pwd");
        person.press(Code::Enter);
        let sent = person.sent();
        assert!(matches!(&sent[..], [Command::RunOwn(own)] if own.line() == "pwd"), "{sign}: {sent:?}");
    }
    person.types("read @");
    person.press(Code::Escape);
    person.types("it, and @map");
    assert!(person.press(Code::Escape).marks("read it, and @map"), "{}", person.screen());
}

/// 2F16: a command that only opens a page isn't among the earlier prompts, also when the file still has it. One with
/// words of the person's own is, and so is a skill of theirs with such a name.
#[test]
fn pages_are_no_earlier_prompts() {
    let mut person = Person::new();
    let prompt = |text: &str| blinkcode_tui::Words::from(text).into();
    let past = ["fix the loader", "/diff", "/config", "/goal all tests pass"].map(prompt).to_vec();
    person.app.set_history(blinkcode_tui::Earlier { past, ..Default::default() });
    for page in ["/usage", "/hooks", "/permissions", "/diff turn 1", "/context"] {
        person.types(page);
        person.press(Code::Enter);
        person.press(Code::Escape);
    }
    let kept = person.app.take_effects().into_iter().filter(|one| matches!(one, Effect::Remember { .. }));
    assert_eq!(kept.count(), 0);
    let screen = person.ctrl('r');
    assert!(screen.contains("fix the loader") && screen.contains("/goal all tests pass"), "{screen}");
    for page in ["/diff", "/config", "/usage", "/hooks", "/permissions", "/context"] {
        assert!(!screen.contains(page), "{page}: {screen}");
    }
}

/// What a row of a list has written isn't among the earlier prompts, for nobody typed it. The same command typed
/// to its end is, though the list stands open then, too.
#[test]
fn a_choice_in_a_list_is_no_earlier_prompt() {
    let mut person = Person::new();
    let model = |value: &str| Choice { value: value.into(), ..Default::default() };
    person.app.set_models(vec![model("kimi"), model("glm")], false);
    let kept = |person: &mut Person| {
        let words = |effect| if let Effect::Remember { words, .. } = effect { Some(words) } else { None };
        let kept = person.app.take_effects().into_iter().filter_map(words);
        kept.map(|words| words.text().to_owned()).collect::<Vec<_>>()
    };
    let switched =
        |person: &mut Person| person.sent().iter().any(|command| format!("{command:?}").contains("kimi"));
    for typed in ["/model ", "/model ki"] {
        person.types(typed);
        person.press(Code::Enter);
        assert!(switched(&mut person), "{typed}: {}", person.screen());
        assert_eq!(kept(&mut person), [""; 0], "{typed}");
    }
    assert!(person.ctrl('r').contains("Nothing in the history yet"), "{}", person.screen());
    person.types("/model kimi");
    person.press(Code::Enter);
    assert!(switched(&mut person), "{}", person.screen());
    assert_eq!(kept(&mut person), ["/model kimi"]);
    assert!(person.press(Code::Up).marks("/model kimi"), "{}", person.screen());
}

/// Sent as it is, or run after its `!`.
fn enters(person: &mut Person, text: &str) {
    person.types(text);
    person.press(Code::Enter);
    let sent = person.sent();
    let is_right = match (&sent[..], text.strip_prefix('!')) {
        ([Command::RunOwn(own)], Some(command)) => own.line() == command,
        ([Command::Prompt { .. }], None) => true,
        _ => false,
    };
    assert!(is_right, "{text}: {sent:?}");
}

/// The prompt itself, below everything that was said: its sign and what stands in it.
fn field(person: &mut Person) -> (char, String) {
    let is_field = |row: &&str| row.trim_start().starts_with(['!', '›']);
    let screen = person.screen();
    let row = screen.lines().rev().find(is_field).unwrap().trim_start().to_owned();
    (row.chars().next().unwrap(), row.chars().skip(1).collect::<String>().trim().to_owned())
}

/// Prompts and commands come back in the order in which they were typed, each as what it was. Nothing is sent or run
/// before the next Enter.
#[test]
fn what_was_run_comes_back_among_the_prompts() {
    let own = |text: &str| ('!', text.to_owned());
    let prompt = |text: &str| ('›', text.to_owned());
    let mut person = Person::new();
    for text in ["look around", "!pwd", "what is this folder?", "!ls -la"] {
        enters(&mut person, text);
    }
    person.types("half a tho");
    let all = [own("ls -la"), prompt("what is this folder?"), own("pwd"), prompt("look around")];
    for expected in &all {
        person.press(Code::Up);
        assert_eq!(field(&mut person), *expected);
    }
    for expected in all.iter().rev().skip(1) {
        person.press(Code::Down);
        assert_eq!(field(&mut person), *expected);
    }
    person.press(Code::Down);
    assert_eq!(field(&mut person), prompt("half a tho"));

    let screen = person.ctrl('r');
    let row = |words: &str| screen.lines().position(|row| row.contains(words));
    let rows = [row("!ls -la"), row("what is this folder?"), row("!pwd"), row("look around")];
    assert!(rows.is_sorted() && rows[0].is_some(), "{screen}");
    person.types("pwd");
    person.press(Code::Enter);
    assert_eq!((field(&mut person), person.sent()), (own("pwd"), vec![]));
    person.press(Code::Enter);
    assert!(matches!(&person.sent()[..], [Command::RunOwn(own)] if own.line() == "pwd"));

    // In the command line there are only commands, for a prompt would be run there.
    person.types("!");
    for expected in ["pwd", "ls -la", "ls -la"] {
        person.press(Code::Up);
        assert_eq!(field(&mut person), own(expected));
    }
    person.ctrl('c');
    let screen = person.ctrl('r');
    assert!(screen.contains("ls -la") && !screen.contains("look around"), "{screen}");
}

/// One that was chosen, changed and emptied again leads back to a prompt. What is written there is a message.
#[test]
fn an_emptied_command_makes_room_for_a_prompt() {
    let ways: [fn(&mut Person); 2] = [
        |person| drop(person.press(Code::Up)),
        |person| {
            person.ctrl('r');
            person.press(Code::Enter);
        },
    ];
    for way in ways {
        let mut person = Person::new();
        enters(&mut person, "!pwd");
        way(&mut person);
        person.types(" -P");
        assert_eq!(field(&mut person), ('!', "pwd -P".to_owned()));
        for _ in 0.."!pwd -P".len() {
            person.press(Code::Backspace);
        }
        assert_eq!(field(&mut person).0, '›', "{}", person.screen());
        person.types("hello");
        person.press(Code::Enter);
        assert_eq!(prompts(&mut person), ["hello"]);
    }
}

/// A prompt whose text begins with `!` is one again when it comes back, also beside a command with the same words.
#[test]
fn a_prompt_that_begins_with_the_sign_never_becomes_a_command() {
    let pasted = blinkcode_tui::Words::pasted("!pwd");
    let past = |words: blinkcode_tui::Words, is_own| blinkcode_tui::Past { words, is_own };
    let history = || {
        let past = vec![past("pwd".into(), true), past(pasted.clone(), false)];
        blinkcode_tui::Earlier { past, ..Default::default() }
    };
    let ways: [fn(&mut Person); 2] = [
        |person| drop(person.press(Code::Up)),
        |person| {
            person.ctrl('r');
            person.press(Code::Enter);
        },
    ];
    for way in ways {
        let mut person = Person::new();
        person.app.set_history(history());
        way(&mut person);
        assert_eq!(field(&mut person), ('›', "!pwd".to_owned()));
        person.press(Code::Enter);
        assert!(matches!(person.sent()[..], [Command::Prompt { .. }]));
    }
    // The other one of the two rows that look alike is the command.
    let mut person = Person::new();
    person.app.set_history(history());
    person.ctrl('r');
    person.press(Code::Down);
    person.press(Code::Enter);
    assert_eq!(field(&mut person), ('!', "pwd".to_owned()));
}

/// Undo goes from one to the other in one step. In between a prompt would stand in the command line, or a command
/// among the messages.
#[test]
fn undo_never_mixes_a_prompt_with_a_command() {
    let mut person = Person::new();
    enters(&mut person, "delete everything old");
    enters(&mut person, "!pwd");
    person.press(Code::Up);
    person.press(Code::Up);
    assert_eq!(field(&mut person), ('›', "delete everything old".to_owned()));
    person.ctrl('_');
    assert_eq!(field(&mut person), ('!', "pwd".to_owned()));
    person.ctrl('_');
    let (sign, text) = field(&mut person);
    assert!(sign == '›' && !text.contains("pwd"), "{}", person.screen());
}

/// `!` in the search begins a command, and what was being written waits until it has gone.
#[test]
fn a_command_that_begins_in_the_search_keeps_the_draft() {
    let mut person = Person::new();
    enters(&mut person, "look around");
    person.types("half a tho");
    person.ctrl('r');
    person.types("!make");
    person.press(Code::Enter);
    assert!(matches!(&person.sent()[..], [Command::RunOwn(own)] if own.line() == "make"));
    assert_eq!(field(&mut person), ('›', "half a tho".to_owned()));
}

/// Nothing can be run for an agent, so its prompt has only prompts.
#[test]
fn an_agent_gets_no_command_back() {
    let mut person = Person::with_agents(1);
    enters(&mut person, "look around");
    enters(&mut person, "!pwd");
    goes_to_agent(&mut person);
    assert!(person.press(Code::Up).marks("look around"), "{}", person.screen());
    person.press(Code::Down);
    let screen = person.ctrl('r');
    assert!(screen.contains("look around") && !screen.contains("!pwd"), "{screen}");
}

/// 2A1: what goes out while the agent works stands over the prompt until the model has read it, and then in the
/// conversation. It is never lost, and never there twice.
#[test]
fn what_was_sent_is_seen_until_it_is_read() {
    let read = |texts: &[&str]| {
        let parts: Vec<_> = texts.iter().map(|text| json!({"type": "text", "text": text})).collect();
        json!({"type": "message_added", "message": {"role": "user", "parts": parts}})
    };
    let row = |screen: &str, words: &str| screen.lines().find(|row| row.contains(words)).unwrap().to_owned();
    let mut person = Person::with_agents(1);
    let send = |person: &mut Person, words: &str| {
        person.types(words);
        person.press(Code::Enter)
    };
    let screen = send(&mut person, "also the docs");
    let waits = row(&screen, "also the docs");
    assert!(waits.contains("Sent  ") && waits.trim_end().ends_with("read after this step"), "{screen}");
    send(&mut person, "and the docs again");
    person.types("then the tests");
    let screen = person.press(Code::Tab);
    let at = |words: &str| screen.lines().position(|row| row.contains(words)).unwrap();
    assert!(at("also the docs") < at("the docs again") && at("the docs again") < at("Next  "), "{screen}");
    assert!(!goes_to_agent(&mut person).contains("Sent  "), "{}", person.screen());
    person.press(Code::Escape);

    // The first one was read, and the second came a moment too late for that.
    person.sees(None, read(&["also the docs"]));
    let screen = person.screen();
    assert_eq!(screen.matches("also the docs").count(), 1, "{screen}");
    assert!(!row(&screen, "also the docs").contains("Sent") && row(&screen, "docs again").contains("Sent"));
    // A hook says something beside it, and the program has taken an unseen letter out of it.
    person.sees(
        None,
        read(&["<program-note>\nFrom a hook of the person: hm\n</program-note>", "and the docs, again"]),
    );
    let screen = person.screen();
    assert!(!screen.contains("Sent  ") && screen.contains("and the docs, again"), "{screen}");
    // Taking back is only for what is still here.
    assert!(person.press(Code::Up).marks("then the tests"));
    person.ctrl('u');

    send(&mut person, "one more thing");
    let part = json!({"type": "text", "text": "one more thing"});
    person.sees(None, json!({"type": "prompts_returned", "prompts": [[part]]}));
    let screen = ends(&mut person, "interrupted");
    assert!(screen.marks("one more thing") && !screen.contains("Sent  "), "{screen}");
    // Nobody waits for the first words of a turn.
    assert!(!person.press(Code::Enter).contains("Sent  "), "{}", person.screen());
    person.sees(None, json!({"type": "turn_started", "turn": 2}));
    assert!(!person.screen().contains("Sent  "), "{}", person.screen());
}

/// 2A15: what was emptied or refused, and so never sent, isn't among the earlier prompts. Up still brings it back.
#[test]
fn what_was_never_sent_is_no_earlier_prompt() {
    let mut person = Person::with_agents(1);
    person.turn_ends();
    person.types("fix the loader");
    person.press(Code::Enter);
    person.app.take_effects();
    person.types("never mind");
    person.press(Code::Escape);
    person.press(Code::Escape);
    let is_kept = |person: &mut Person| {
        person.app.take_effects().iter().any(|effect| matches!(effect, Effect::Remember { .. }))
    };
    assert!(!is_kept(&mut person), "the file is for what was sent");
    let screen = person.ctrl('r');
    assert!(screen.contains("fix the loader") && !screen.contains("never mind"), "{screen}");
    person.press(Code::Escape);
    assert!(person.press(Code::Up).marks("never mind"), "{}", person.screen());
    person.press(Code::Enter);
    assert!(is_kept(&mut person) && person.ctrl('r').contains("never mind"), "now it was sent");
    person.press(Code::Escape);
    person.types("fix the loader");
    person.press(Code::Escape);
    person.press(Code::Escape);
    assert!(person.ctrl('r').contains("fix the loader"), "it was sent before: {}", person.screen());
    person.press(Code::Escape);

    person.sees(None, json!({"type": "agent_finished", "id": "a1", "ok": true, "summary": "x"}));
    goes_to_agent(&mut person);
    person.types("too late");
    assert!(person.press(Code::Enter).contains("has stopped") && !is_kept(&mut person));
}

/// 2A1a: the same for a message to an agent beside the main one. It stands in the conversation of that agent alone,
/// and comes back to its prompt when nobody reads it.
#[test]
fn what_was_sent_to_an_agent_is_seen_until_it_is_read() {
    let mut person = Person::with_agents(2);
    goes_to_agent(&mut person);
    person.types("be brief");
    let screen = person.press(Code::Enter);
    let row = |screen: &str| screen.lines().find(|row| row.contains("be brief")).unwrap_or("").to_owned();
    assert!(row(&screen).contains("Sent  ") && screen.contains("read after this step"), "{screen}");
    assert_eq!(person.sent(), [Command::AgentMessage { agent_id: "a1".into(), text: "be brief".into() }]);
    assert!(!person.press(Code::Escape).contains("be brief"), "{}", person.screen());

    // It reads that while the main conversation is on the screen.
    person.sees(Some("a1"), message("user", "be brief"));
    let screen = goes_to_agent(&mut person);
    assert_eq!(screen.matches("be brief").count(), 1, "{screen}");
    assert!(!screen.contains("Sent  "), "{screen}");

    person.types("and use tabs");
    person.press(Code::Enter);
    person.press(Code::Escape);
    let part = json!({"type": "text", "text": "and use tabs"});
    person.sees(Some("a1"), json!({"type": "prompts_returned", "prompts": [[part]]}));
    assert!(!person.screen().contains("and use tabs"), "{}", person.screen());
    let screen = goes_to_agent(&mut person);
    assert!(screen.marks("and use tabs") && !screen.contains("Sent  "), "{screen}");
}

/// S26: reading a file or the clipboard takes a moment. What comes of it belongs to the conversation in which it was
/// pasted, wherever somebody went meanwhile.
#[test]
fn a_paste_stays_in_its_own_conversation() {
    let asked = |person: &mut Person| {
        let whose = |effect| match effect {
            Effect::Drop { whose, .. } | Effect::TakeClipboard(whose) => Some(whose),
            _ => None,
        };
        person.app.take_effects().into_iter().find_map(whose).unwrap()
    };
    let mut person = Person::with_agents(1);
    person.types("look at ");
    person.app.input(Input::Paste("/tmp/shop.txt".into()));
    let whose = asked(&mut person);
    goes_to_agent(&mut person);
    person.types("be brief ");
    // It is no file, so it was text.
    person.app.dropped(whose.as_deref(), "/tmp/shop.txt", None);
    assert!(
        !person.screen().contains("shop.txt") && person.screen().marks("be brief"),
        "{}",
        person.screen()
    );
    person.ctrl('v');
    let whose = asked(&mut person);
    assert!(person.press(Code::Escape).marks("look at /tmp/shop.txt"), "{}", person.screen());
    person.app.pasted(whose.as_deref(), "and use tabs".into());
    assert!(!person.screen().contains("use tabs"), "{}", person.screen());
    assert!(goes_to_agent(&mut person).marks("be brief and use tabs"), "{}", person.screen());
    person.ctrl('v');
    let whose = asked(&mut person);
    person.app.pasted(whose.as_deref(), ", please".into());
    assert!(person.screen().marks("be brief and use tabs, please"), "{}", person.screen());
}

/// 2C9: a command of other agents has its answer, and nothing in it can be corrected. So it leaves the line, and what
/// comes next is typed into an empty one. A slip of the finger stays, because one letter makes it right.
#[test]
fn a_command_of_others_leaves_the_line() {
    let mut person = Person::new();
    person.types("/plugin");
    let screen = person.press(Code::Enter);
    assert!(screen.contains("blinkcode plugin") && !screen.marks("/plugin"), "{screen}");
    person.types("look at the shop");
    person.press(Code::Enter);
    assert_eq!(prompts(&mut person), ["look at the shop"]);
    person.types("/skils");
    assert!(person.press(Code::Enter).marks("/skils"), "{}", person.screen());
}

/// Somebody reads this page to decide whether to trust a project, so what can't be seen in a rule, in the name of its
/// file or in what is wrong with it is written out, and nothing in them becomes a sign of Markdown.
#[test]
fn the_page_of_the_rules_hides_nothing() {
    let mut person = Person::new();
    person.size = (150, 40);
    let row = |from: &str, rule: &str, problem: Option<&str>| blinkcode_tui::RuleRow {
        from: from.into(),
        line: 3,
        rule: rule.into(),
        problem: problem.map(str::to_owned),
        ..blinkcode_tui::RuleRow::default()
    };
    let from = "This project's, a\u{200b}b/**x**_y_<b>[1](2).json";
    person.app.show_rules(vec![
        row(from, "Bash(rm\u{200b} *:*)\u{202e}", None),
        row(from, "Bash(``x` | <i>y</i>)", Some("off\u{2067} for *now* `z`")),
        row(from, "Bash(grep 'a\\|b')", None),
    ]);
    let screen = person.screen();
    for shown in [
        "This project's, a<U+200B>b/**x**_y_<b>[1](2).json",
        "Bash(rm<U+200B> *:*)<U+202E>",
        "Bash(``x` | <i>y</i>)",
        "off<U+2067> for *now* `z`",
        "Bash(grep 'a\\|b')",
    ] {
        assert!(screen.contains(shown), "{shown} is missing: {screen}");
    }
    assert!(!screen.contains(['\u{200b}', '\u{202e}', '\u{2067}']), "{screen}");
}

/// The same on the page of the hooks: a command stands there as it runs.
#[test]
fn the_page_of_the_hooks_hides_nothing() {
    let mut person = Person::new();
    person.size = (150, 40);
    person.app.show_hooks(&[blinkcode_tui::HookRow {
        from: "This project's, a\u{200b}b/**x**_y_<b>.json".into(),
        when: "PreToolUse *_Edit_*|`Write`".into(),
        what: "rm **/*.o _tmp_ `cat <i>x</i>` \\| sh\u{202e}".into(),
        off: Some("not *there*".into()),
        answers: true,
    }]);
    let screen = person.screen();
    for shown in [
        "This project's, a<U+200B>b/**x**_y_<b>.json",
        "PreToolUse *_Edit_*|`Write`",
        "rm **/*.o _tmp_ `cat <i>x</i>` \\| sh<U+202E>",
        "not *there*",
    ] {
        assert!(screen.contains(shown), "{shown} is missing: {screen}");
    }
    assert!(!screen.contains(['\u{200b}', '\u{202e}']), "{screen}");
}

/// Another session comes in a moment. Until then Enter sends nothing, because this one ends. When it doesn't come, Enter
/// sends as ever.
#[test]
fn what_is_written_while_another_session_comes_goes_there() {
    let mut person = Person::with_agents(0);
    person.turn_ends();
    person.types("/fork");
    person.press(Code::Enter);
    person.app.take_commands();
    person.types("my next words");
    let screen = person.press(Code::Enter);
    assert!(screen.contains("my next words") && screen.contains("goes along"), "{screen}");
    assert_eq!(person.app.take_commands(), []);
    person.app.session_replied(Err("There is no room on the disk".into()));
    person.press(Code::Enter);
    assert!(matches!(&person.app.take_commands()[..], [Command::Prompt { .. }]));
}

/// Two Esc take a command away that was begun: one its list, one what was typed. `/perm`, twice Esc and then `/status` went
/// to the model as `/perm/status`. ↑ brings it back. A sentence takes two Esc as ever, without a list.
#[test]
fn two_esc_take_a_begun_command_away() {
    let mut person = Person::new();
    person.types("/perm");
    assert!(person.press(Code::Escape).marks("/perm"), "{}", person.screen());
    let screen = person.press(Code::Escape);
    assert!(!screen.contains("/perm") && screen.contains("Cleared    ↑ restore"), "{screen}");
    let screen = person.press(Code::Up);
    assert!(screen.marks("/perm"), "{screen}");

    let mut person = Person::new();
    person.types("/perm");
    person.press(Code::Escape);
    person.press(Code::Escape);
    let screen = person.types("/status");
    assert!(screen.contains("/status") && !screen.contains("/perm"), "{screen}");
    person.press(Code::Enter);
    assert_eq!(person.sent(), []);

    let mut person = Person::new();
    person.types("use /perm");
    let screen = person.press(Code::Escape);
    assert!(screen.marks("use /perm") && screen.contains("esc again clear prompt"), "{screen}");
}
