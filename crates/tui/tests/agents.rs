//! Moments between a person, the main agent and others that work beside it.

#![allow(clippy::unwrap_used, reason = "a test that can't find its rows should fail")]

mod support;

use blinkcode_protocol::Command;
use blinkcode_protocol::Event;
use blinkcode_testkit::look::Marks as _;
use blinkcode_tui::{Code, Effect, Input, Look};
use serde_json::json;
use support::*;

/// AGENT-061: what is being written stays, with its cursor, when an agent is done and the main one
/// goes on with it.
#[test]
fn a_draft_stays_when_an_agent_comes_back() {
    let mut person = Person::with_agents(1);
    person.turn_ends();
    person.types("half a line");
    (0..4).for_each(|_| drop(person.press(Code::Left)));
    person.sees(None, json!({"type": "agent_finished", "id": "a1", "ok": true, "summary": "It is done"}));
    person.sees(None, json!({"type": "turn_started", "turn": 2}));
    person.sees(None, json!({"type": "text_delta", "text": "The agent says it is done."}));
    let screen = person.types("whole ");
    assert!(screen.marks("half a whole line") && screen.contains("says it is done"), "{screen}");
    assert_eq!(person.sent(), []);
}

/// One that had ended works again when somebody goes on with it, and the screen counts it.
#[test]
fn an_agent_that_goes_on_is_at_work_again() {
    let mut person = Person::with_agents(1);
    person.turn_ends();
    person.waits(60_000);
    let ends = json!({"type": "agent_finished", "id": "a1", "ok": false, "summary": "x", "stopped": true});
    person.sees(None, ends.clone());
    assert!(!person.screen().contains("1 agent"), "{}", person.screen());
    person.starts("a1", "a1, continued", "and the tests too");
    person.waits(2_000);
    let screen = person.screen();
    assert!(screen.contains("1 agent") && !screen.contains("1m"), "{screen}");
    person.sees(None, ends);
    assert!(!person.screen().contains("1 agent"), "{}", person.screen());
}

/// AGENT-076
#[test]
fn clearing_the_line_stops_nobody() {
    let mut person = Person::with_agents(6);
    person.turn_ends();
    person.types("abc");
    let screen = person.ctrl('c');
    assert!(!screen.marks("abc") && screen.contains("6 agents"), "{screen}");
    assert_eq!(person.sent(), []);
}

/// AGENT-119: the second question comes a moment before the answer to the first one.
#[test]
fn a_question_never_changes_under_the_finger() {
    let mut person = Person::with_agents(2);
    person.asks(Some("a1"), "first", "make one");
    person.screen();
    person.waits(2_000);
    person.asks(Some("a2"), "second", "make two");
    let screen = person.screen();
    assert!(screen.contains("make one") && !screen.contains("make two"), "{screen}");
    person.press(Code::Enter);
    assert_eq!(person.sent(), allowed("first"));
    // The next one has to be read before a key counts.
    person.press(Code::Enter);
    assert_eq!(person.sent(), []);
}

/// AGENT-120: the question comes after the first letter.
#[test]
fn letters_for_the_prompt_answer_nothing() {
    let mut person = Person::with_agents(1);
    person.types("y");
    person.asks(Some("a1"), "p", "rm -rf dist");
    let screen = person.types("es please");
    assert!(screen.contains("yes please") && screen.contains("rm -rf dist"), "{screen}");
    assert_eq!(person.sent(), []);
    // The words go out, and the question is still one.
    let screen = person.press(Code::Enter);
    assert!(matches!(&person.sent()[..], [Command::Prompt { .. }]));
    assert!(screen.contains("rm -rf dist"), "{screen}");
}

/// AGENT-123
#[test]
fn a_question_says_who_asks_and_where() {
    let mut person = Person::with_agents(3);
    person.size = (40, 24);
    for n in 1..=3 {
        person.asks(Some(&format!("a{n}")), &format!("p{n}"), "rm -rf dist");
    }
    for n in 1..=3 {
        let screen = person.screen();
        for part in [&format!("agent {n}"), "rm -rf dist", "/work/shop"] {
            assert!(screen.contains(part), "{part}:\n{screen}");
        }
        person.press(Code::Tab);
    }
}

/// AGENT-124: a question is in sight from the conversation of another agent, and from the list.
#[test]
fn a_question_is_seen_from_everywhere() {
    let mut person = Person::with_agents(8);
    person.ctrl('t');
    person.types("agent 7");
    assert!(person.press(Code::Enter).contains("Message agent 7"));
    person.asks(Some("a5"), "p", "make");
    assert!(person.screen().contains("agent 5: Run this command?"));
    person.waits(2_000);
    let screen = person.press(Code::Enter);
    assert_eq!(person.sent(), allowed("p"));
    assert!(screen.contains("Message agent 7"), "and back where one was:\n{screen}");
}

/// AGENT-189: agents end all the time while somebody goes down the list.
#[test]
fn the_marked_agent_stays_marked() {
    let mut person = Person::with_agents(200);
    person.ctrl('t');
    for n in 1..=10 {
        person.press(Code::Down);
        for end in [n + 100, n + 150] {
            let id = format!("a{end}");
            person.sees(None, json!({"type": "agent_finished", "id": id, "ok": n % 2 == 0, "summary": "x"}));
        }
        person.starts(&format!("new{n}"), &format!("late {n}"), "more");
    }
    let screen = person.press(Code::Enter);
    assert!(screen.contains("Message agent 11"), "{screen}");
}

/// AGENT-190: each conversation keeps the place where it was read.
#[test]
fn every_conversation_keeps_its_place() {
    let mut person = Person::with_agents(1);
    for n in 0..100 {
        person.sees(None, message("assistant", &format!("main line {n}")));
        person.sees(Some("a1"), message("assistant", &format!("other line {n}")));
    }
    let top = |screen: &str| screen.lines().find(|row| row.contains("line")).unwrap().trim().to_owned();
    person.screen();
    let go = |person: &mut Person, pages: usize| {
        (0..pages).for_each(|_| drop(person.press(Code::PageUp)));
        top(&person.screen())
    };
    let main = go(&mut person, 3);
    let open = |person: &mut Person| {
        person.ctrl('t');
        person.press(Code::Enter)
    };
    open(&mut person);
    let other = go(&mut person, 5);
    assert!(main.contains("main line") && other.contains("other line"), "{main} {other}");
    person.sees(None, message("assistant", "one more"));
    person.sees(Some("a1"), message("assistant", "one more"));
    assert_eq!(top(&person.press(Code::Escape)), main);
    assert_eq!(top(&open(&mut person)), other);
}

/// AGENT-192
#[test]
fn the_view_of_an_agent_shows_its_own_model_and_context() {
    let mut person = Person::with_agents(1);
    let used = |model: &str, input: u64, usd: f64| {
        json!({"type": "usage_updated", "model": model, "context_window": 100_000,
            "usage": {"input": input, "cache_read": 0, "cache_write": 0, "output": 0, "reasoning": 0},
            "cost": {"usd": usd, "reported": true}})
    };
    person.sees(None, used("a/big", 80_000, 1.5));
    person.sees(Some("a1"), used("b/small", 5_000, 0.25));
    let main = person.screen();
    assert!(main.contains("big") && main.contains("80% context") && !main.contains('$'), "{main}");
    person.ctrl('t');
    let agent = person.press(Code::Enter);
    assert!(agent.contains("small") && agent.contains("5% context"), "{agent}");
    assert!(!agent.contains("80%"), "{agent}");
    // Before its first word there is its task, and Esc has one meaning.
    assert!(agent.contains("Task        part 1 of the work") && !agent.contains("esc stop"), "{agent}");
}

/// A copy of a session begins with the conversation of the other one, and not with what that one has used.
#[test]
fn a_copy_has_used_nothing_yet() {
    let mut person = Person::new();
    person.app.set_look(Look { cost: true, ..Look::default() });
    let used = |input: u64, usd: f64| {
        json!({"type": "usage_updated", "model": "a/big", "context_window": 100_000,
            "usage": {"input": input, "cache_read": 0, "cache_write": 0, "output": 0, "reasoning": 0},
            "cost": {"usd": usd, "reported": true}})
    };
    person.sees(None, message("user", "hello"));
    person.sees(None, used(40_000, 1.5));
    let start = |of: Option<&str>| {
        json!({"type": "session_started", "session_id": "two", "cwd": "/work/shop", "model": "a/big",
            "permission_mode": "default", "version": "0.1.3", "forked_from": of})
    };
    assert!(person.screen().contains("$1.50"), "{}", person.screen());
    person.sees(None, start(Some("one")));
    let screen = person.screen();
    assert!(screen.contains("40% context") && !screen.contains("$1.50"), "{screen}");
    person.sees(None, used(50_000, 0.25));
    assert!(person.screen().contains("$0.25"), "{}", person.screen());
}

/// Going back to before a plan was approved takes it away, and the way back brings it again.
#[test]
fn a_plan_goes_back_with_the_conversation() {
    let mut person = Person::new();
    person.sees(None, message("user", "plan it"));
    let before = person.last_event();
    person.sees(None, json!({"type": "plan_proposed", "request_id": "p", "plan": "Sort the shelves."}));
    person.sees(None, json!({"type": "plan_answered", "request_id": "p", "approved": true}));
    let asks = |person: &mut Person| {
        person.ctrl('u');
        person.types("/plan");
        let screen = person.press(Code::Enter);
        person.press(Code::Escape);
        screen
    };
    assert!(asks(&mut person).contains("Sort the shelves."));
    let back = |to: u64| json!({"type": "rewound", "to_event": to, "files": [], "conversation": true});
    person.sees(None, back(before));
    let undone = person.last_event();
    let screen = asks(&mut person);
    assert!(screen.contains("No plan yet") && !screen.contains("Sort"), "{screen}");
    person.sees(None, back(undone));
    assert!(asks(&mut person).contains("Sort the shelves."));
}

/// A turn whose files were taken back says so and offers no undo, until a redo returns to before that. Going back
/// with the conversation alone changes nothing about the files.
#[test]
fn a_turn_that_was_undone_says_so() {
    let mut person = Person::with_agents(0);
    person.size = (100, 40);
    let mut prompts = Vec::new();
    for (turn, lines) in [(1, 11), (2, 22)] {
        person.sees(None, message("user", &format!("prompt {turn}")));
        prompts.push(person.last_event());
        let files =
            json!({"changed": 1, "created": 0, "deleted": 0, "lines_added": lines, "lines_removed": 0});
        let usage = json!({"input": 1, "cache_read": 0, "cache_write": 0, "output": 1, "reasoning": 0});
        let receipt = json!({"checks": [], "unproved": [], "files": files, "usage": usage});
        person.sees(None, json!({"type": "turn_receipt", "turn": turn, "receipt": receipt}));
        person.turn_ends();
    }
    // `left` lines are new in the file afterwards.
    let mut back = |to: u64, files: bool, left: usize| {
        let count = json!({"changed": 1, "created": 0, "deleted": 0, "lines_added": 0, "lines_removed": 0});
        let (names, count) = if files { (json!(["a"]), count) } else { (json!([]), json!(null)) };
        let event = json!({"type": "rewound", "to_event": to, "files": names, "count": count,
            "conversation": !files});
        person.sees(None, event);
        let head = format!("diff --git a/a b/a\n--- a/a\n+++ b/a\n@@ -1 +1,{left} @@\n");
        let work = blinkcode_tui::read_diff(&(head + &"+new\n".repeat(left)));
        person.app.set_work(if left > 0 { work } else { Vec::new() }, 0);
        let screen = person.screen();
        (
            person.last_event(),
            screen.matches("1 changed   undone").count(),
            screen.contains("1 file changed"),
            screen,
        )
    };
    let (second, undone, is_told, screen) = back(prompts[1], true, 11);
    assert!(undone == 1 && is_told && screen.contains("+11"), "the first turn stands as it was\n{screen}");
    let (first, undone, is_told, screen) = back(prompts[0], true, 0);
    assert!(undone == 2 && !is_told && !screen.contains("/undo"), "{screen}");
    let (_, undone, _, screen) = back(first, true, 11);
    assert_eq!(undone, 1, "back to where only the second one was undone\n{screen}");
    let (_, undone, _, screen) = back(second, true, 33);
    assert_eq!(undone, 0, "{screen}");
    let (alone, undone, _, screen) = back(prompts[1], false, 33);
    assert!(undone == 0 && screen.contains("The conversation went back"), "{screen}");
    let (_, undone, _, screen) = back(alone, false, 33);
    assert!(undone == 0 && screen.contains("+22"), "{screen}");
}

/// Somebody took back what came of this prompt, and it stands in the line again.
fn undone_to(prompt: &str) -> (Person, String) {
    let mut person = Person::with_agents(0);
    person.size = (100, 40);
    person.sees(None, message("user", prompt));
    let at = person.last_event();
    person.turn_ends();
    person.sees(None, json!({"type": "rewound", "to_event": at, "files": [], "conversation": true}));
    let screen = person.screen();
    (person, screen)
}

/// 6P7: also a prompt of several rows says what a key does to it, beside its words or below them.
#[test]
fn a_long_prompt_after_an_undo_says_that_it_is_replaced() {
    const WAYS: &str = "type to replace    → edit";
    for count in [13, 20, 24, 40] {
        let words: Vec<String> = (0..count).map(|at| format!("word{at:02}")).collect();
        let (mut person, screen) = undone_to(&words.join(" "));
        let has_all = |screen: &str| words.iter().all(|word| screen.contains(word.as_str()));
        assert!(screen.contains(WAYS) && has_all(&screen), "{count}: {screen}");
        let screen = person.press(Code::Backspace);
        assert!(!screen.contains("word") && !screen.contains(WAYS), "{count}: {screen}");
    }
}

/// While it works, how a prompt goes out never stands over the words of it.
#[test]
fn how_a_prompt_goes_out_covers_none_of_its_words() {
    let mut person = Person::with_agents(0);
    person.size = (100, 40);
    person.sees(None, message("user", "go"));
    for count in 1..40 {
        let screen = person.types(&format!("word{count:02} "));
        let has_all = (1..=count).all(|at| screen.contains(&format!("word{at:02}")));
        assert!(has_all && screen.contains("ctrl+x ctrl+s now    tab after this"), "{count}: {screen}");
    }
}

/// 4P34: the prompt that a step back brings is like marked text. What is typed or pasted takes its place, and Up has it
/// again. Any other key goes into it.
#[test]
fn the_prompt_of_an_undo_is_replaced_by_what_is_typed() {
    const OLD: &str = "fix the door";
    const WAYS: &str = "type to replace    → edit";
    let undone = || {
        let (person, screen) = undone_to(OLD);
        assert!(screen.marks(OLD) && screen.contains(WAYS), "{screen}");
        person
    };
    for (typed, pasted) in [("new", false), ("/re", false), ("!", false), ("new words", true)] {
        let mut person = undone();
        let screen = if pasted {
            person.app.input(Input::Paste(typed.into()));
            person.screen()
        } else {
            person.types(typed)
        };
        assert!(!screen.contains(OLD) && !screen.contains(WAYS), "{typed}: {screen}");
        assert!(typed == "!" || screen.marks(typed), "{typed}: {screen}");
        assert!(typed != "/re" || screen.contains("/rewind"), "it is a command: {screen}");
        typed.chars().for_each(|_| drop(person.press(Code::Backspace)));
        let screen = person.press(Code::Up);
        assert!(screen.marks(OLD) && !screen.contains(WAYS), "{typed}: {screen}");
    }
    // As everywhere else, what is marked goes as a whole.
    for key in [Code::Backspace, Code::Delete] {
        let mut person = undone();
        let screen = person.press(key);
        assert!(!screen.contains("fix the doo") && !screen.contains(WAYS), "{screen}");
        assert!(person.press(Code::Up).marks(OLD), "{}", person.screen());
    }
    for (key, now) in [(Code::Right, "fix the doors"), (Code::Left, "fix the doosr")] {
        let mut person = undone();
        let screen = person.press(key);
        assert!(screen.contains("fix the doo") && !screen.contains(WAYS), "{screen}");
        assert!(person.types("s").marks(now), "{}", person.screen());
    }
    // As it is it can be sent, and in a narrow window only the words that say how are missing.
    let mut person = undone();
    person.size = (34, 40);
    assert!(person.screen().marks(OLD) && !person.screen().contains("replace"), "{}", person.screen());
    assert!(!person.press(Code::Enter).contains(WAYS));
    let sent = person.app.take_commands();
    assert!(format!("{sent:?}").contains(OLD), "{sent:?}");
}

/// The name of a session is the first thing to go where there is no room, and never takes any from the folder.
#[test]
fn the_name_of_the_session_stands_in_the_first_row() {
    let mut person = Person::with_agents(0);
    person.size = (80, 30);
    let head = |person: &mut Person| {
        let screen = person.screen();
        screen.lines().find(|row| !row.trim().is_empty()).unwrap().trim_end().to_owned()
    };
    let without = head(&mut person);
    person.app.set_name("the refund bug");
    let named = head(&mut person);
    assert!(named.starts_with(&without) && named.ends_with("   the refund bug"), "{named}");
    person.app.set_name(&"long ".repeat(50));
    let long = head(&mut person);
    assert!(long.starts_with(&without) && long.contains("long long") && long.ends_with('…'), "{long}");
    person.size = (32, 30);
    assert!(!head(&mut person).contains("long"), "{}", head(&mut person));
}

/// Each row says what going back to exactly there would take back, as soon as it is counted. The mark stays where
/// somebody has put it, also between two prompts with the same words.
#[test]
fn the_list_of_prompts_fills_with_what_goes_back() {
    let mut person = Person::new();
    let mut prompts = Vec::new();
    for text in ["first", "go on", "go on"] {
        person.sees(None, message("user", text));
        prompts.push(person.last_event());
    }
    person.press(Code::Escape);
    let screen = person.press(Code::Escape);
    assert!(screen.contains("first") && !screen.contains("changed"), "{screen}");
    let all = prompts.iter().rev().copied().collect();
    assert!(person.sent().contains(&Command::CountRewinds { prompts: all }));
    person.press(Code::Down);
    for (at, count) in [(2, 0), (1, 1), (0, 2)] {
        let files =
            json!({"changed": count, "created": 0, "deleted": 0, "lines_added": 0, "lines_removed": 0});
        person.sees(None, json!({"type": "rewind_counted", "to_event": prompts[at], "files": files}));
    }
    let screen = person.screen();
    let row = |words: &str| screen.lines().find(|row| row.contains(words)).unwrap().to_owned();
    assert!(row("2 changed").contains("first") && row("1 changed").marks("go on"), "{screen}");
    person.press(Code::Enter);
    assert_eq!(person.sent(), [Command::PlanRewind { to_event: Some(prompts[1]) }]);
}

/// Fifty at a time are counted, more only where somebody looks, and nothing once the list is closed.
#[test]
fn only_what_is_in_sight_is_counted() {
    let mut person = Person::with_agents(0);
    let mut prompts = Vec::new();
    for n in 0..120 {
        person.sees(None, message("user", &format!("prompt {n}")));
        prompts.push(person.last_event());
    }
    prompts.reverse();
    person.turn_ends();
    person.sent();
    person.press(Code::Escape);
    person.press(Code::Escape);
    let asks = |prompts: &[u64]| [Command::CountRewinds { prompts: prompts.to_vec() }];
    assert_eq!(person.sent(), asks(&prompts[..50]));
    let counted = |person: &mut Person, prompts: &[u64]| {
        let files = json!({"changed": 1, "created": 0, "deleted": 0, "lines_added": 0, "lines_removed": 0});
        for prompt in prompts {
            person.sees(None, json!({"type": "rewind_counted", "to_event": prompt, "files": files}));
        }
    };
    counted(&mut person, &prompts[..50]);
    (0..49).for_each(|_| drop(person.press(Code::Down)));
    assert_eq!(person.sent(), []);
    person.press(Code::Down);
    assert_eq!(person.sent(), asks(&prompts[50..100]));
    person.press(Code::Escape);
    assert_eq!(person.sent(), asks(&[]));
    person.press(Code::Down);
    assert_eq!(person.sent(), [], "said once");
}

/// An earlier session is read in a moment. Its agents have worked as long as they did then.
#[test]
fn agents_of_an_earlier_session_keep_their_time() {
    let mut person = Person::new();
    person.waits(100_000_000);
    for (seq, at, body) in [
        (
            10,
            5_000,
            json!({"type": "agent_started", "id": "a1", "name": "one", "model": "b/small", "task": "x"}),
        ),
        (11, 305_000, json!({"type": "agent_finished", "id": "a1", "ok": true, "summary": "done"})),
    ] {
        let mut event = body;
        (event["seq"], event["at"]) = (json!(seq), json!(at));
        person.app.event(serde_json::from_value::<Event>(event).unwrap());
    }
    let screen = person.ctrl('t');
    assert!(screen.contains("5m"), "{screen}");
}

/// AGENT-193
#[test]
fn words_go_to_the_agent_on_screen_and_commands_of_the_main_one_do_not() {
    let mut person = Person::with_agents(7);
    person.ctrl('t');
    person.types("agent 7");
    assert!(person.press(Code::Enter).contains("Message agent 7"));
    person.types("/compact");
    let screen = person.press(Code::Enter);
    assert!(screen.contains("Use /compact in the main conversation    esc back"), "{screen}");
    assert_eq!(person.sent(), []);
    person.ctrl('u');
    person.types("use tabs");
    person.press(Code::Enter);
    assert_eq!(person.sent(), [Command::AgentMessage { agent_id: "a7".into(), text: "use tabs".into() }]);
    person.types("and spaces");
    person.sees(None, json!({"type": "agent_finished", "id": "a7", "ok": true, "summary": "x"}));
    let screen = person.press(Code::Enter);
    assert!(screen.contains("This agent has stopped") && screen.marks("and spaces"), "{screen}");
    assert_eq!(person.sent(), []);
}

/// AGENT-194: both stream at the same time.
#[test]
fn each_piece_shows_under_its_own_agent() {
    let mut person = Person::with_agents(1);
    for _ in 0..30 {
        person.sees(None, json!({"type": "text_delta", "text": "main "}));
        person.sees(Some("a1"), json!({"type": "text_delta", "text": "other "}));
    }
    let main = person.screen();
    assert!(main.contains("main main") && !main.contains("other"), "{main}");
    person.ctrl('t');
    let agent = person.press(Code::Enter);
    assert!(agent.contains("other other") && !agent.contains("main main"), "{agent}");
}

/// AGENT-197
#[test]
fn agents_of_one_name_can_be_told_apart() {
    let mut person = Person::with_agents(0);
    person.size = (60, 70);
    for n in 1..=50 {
        person.starts(&format!("e{n}"), "Explore", &format!("look at folder {n:02}"));
        person.sees(Some(&format!("e{n}")), message("assistant", "I look around."));
    }
    let screen = person.ctrl('t');
    for n in 2..=50 {
        let row = screen.lines().find(|row| row.contains(&format!("Explore {n} ")));
        assert!(row.is_some_and(|row| row.contains(&format!("folder {n:02}"))), "{n}:\n{screen}");
    }
    let screen = person.types("folder 37");
    assert!(screen.contains("Explore 37") && !screen.contains("Explore 36"), "{screen}");
}

/// AGENT-199: one has said nothing for four minutes, and can be found by that.
#[test]
fn an_agent_that_stands_still_looks_different() {
    let mut person = Person::with_agents(3);
    for _ in 0..24 {
        person.waits(10_000);
        for id in ["a1", "a3"] {
            person.sees(Some(id), json!({"type": "text_delta", "text": "word "}));
        }
    }
    person.waits(5_000);
    let screen = person.ctrl('t');
    let row = |name: &str| screen.lines().find(|row| row.contains(name)).unwrap();
    assert!(row("agent 2").contains("no answer for 4m"), "{screen}");
    assert!(!row("agent 1").contains("no answer") && !row("agent 3").contains("no answer"), "{screen}");
    assert!(person.app.wakes_at().is_some_and(|at| at <= person.now + 1_000), "its clocks go on");
    let screen = person.types("no answer");
    assert!(screen.contains("agent 2") && !screen.contains("agent 1"), "{screen}");
}

/// AGENT-200: all of them end at once.
#[test]
fn the_number_of_agents_at_work_is_right() {
    let mut person = Person::with_agents(6);
    assert!(person.screen().contains("6 agents"));
    for n in 1..=6 {
        person
            .sees(None, json!({"type": "agent_finished", "id": format!("a{n}"), "ok": true, "summary": "x"}));
    }
    person.sees(None, json!({"type": "compacted", "before_tokens": 90, "after_tokens": 9, "summary": "s"}));
    let screen = person.screen();
    assert!(!screen.contains("6 agents") && !screen.contains("1 agent"), "{screen}");
    assert!(person.ctrl('t').contains("6 done"));
}

/// AGENT-202
#[test]
fn a_notice_says_who_still_works() {
    let mut person = Person::with_agents(3);
    person.app.input(Input::Focus(false));
    person.turn_ends();
    let notices = |person: &mut Person| -> Vec<String> {
        let effects = person.app.take_effects().into_iter();
        effects
            .filter_map(|effect| if let Effect::Notify(text) = effect { Some(text) } else { None })
            .collect()
    };
    assert_eq!(notices(&mut person), ["Done after 9.0s. 3 agents still work"]);
    assert!(person.app.title().unwrap().starts_with("working: "), "{:?}", person.app.title());
    for n in 1..=3 {
        person
            .sees(None, json!({"type": "agent_finished", "id": format!("a{n}"), "ok": true, "summary": "x"}));
    }
    person.sees(None, json!({"type": "turn_started", "turn": 2}));
    person.turn_ends();
    assert_eq!(notices(&mut person), ["Done after 9.0s"]);
    assert!(!person.app.title().unwrap().contains("working"), "{:?}", person.app.title());
}

/// On a slow line a word, Enter and the words after it arrive at once. They belong to the agent that Enter
/// opened, and neither they nor a paste go to a prompt that nobody sees.
#[test]
fn words_behind_an_enter_reach_the_agent_they_were_typed_for() {
    let mut person = Person::with_agents(5);
    person.types("my draft");
    person.ctrl('t');
    person.app.input(Input::Burst("agent 2\nbe brief".into()));
    let screen = person.screen();
    assert!(screen.marks("be brief") && !screen.contains("my draft"), "{screen}");
    assert_eq!(person.sent(), []);
    person.ctrl('t');
    person.app.input(Input::Paste("agent 4\n".into()));
    let screen = person.screen();
    assert!(screen.contains("Filter  agent 4") && !screen.contains("agent 3 "), "{screen}");
    assert!(person.press(Code::Enter).contains("Message agent 4"));
    assert!(person.press(Code::Escape).marks("my draft"));
}

/// The question of an agent stands on the screen at once with its name, whatever else is open there, and
/// nothing beside it says that the model is silent.
#[test]
fn a_question_of_an_agent_stands_above_everything() {
    type Open = fn(&mut Person);
    let views: [(&str, Open); 8] = [
        ("the conversation", |_| {}),
        ("a draft", |person| drop(person.types("and then"))),
        ("a list at the prompt", |person| drop(person.types("/theme "))),
        ("the models", |person| drop(person.types("/model "))),
        ("the page of the keys", |person| drop(person.types("?"))),
        ("the list of agents", |person| drop(person.ctrl('t'))),
        ("reading", |person| drop(person.ctrl('o'))),
        ("another agent", |person| {
            person.ctrl('t');
            person.press(Code::Down);
            person.press(Code::Enter);
        }),
    ];
    for (view, open) in views {
        let mut person = Person::with_agents(2);
        open(&mut person);
        person.asks(Some("a1"), "r1", "make deploy");
        for _ in 0..2 {
            let screen = person.screen();
            assert!(screen.contains("agent 1: Run this command?"), "{view}: {screen}");
            assert!(screen.contains("make deploy"), "{view}: {screen}");
            assert!(!screen.contains("Nothing from the model"), "{view}: {screen}");
            person.waits(60_000);
        }
    }
}

/// Under "Needs you" the time is how long it has waited, and not how long it has worked.
#[test]
fn an_agent_that_waits_says_how_long() {
    let mut person = Person::with_agents(1);
    person.size = (110, 40);
    person.waits(50_000);
    person.ctrl('t');
    person.asks(Some("a1"), "r1", "make deploy");
    person.waits(3_000);
    let row = |screen: &str| {
        let row = screen.lines().find(|line| line.contains("agent 1 ")).map(str::to_owned);
        row.unwrap_or_else(|| panic!("{screen}"))
    };
    let waits = row(&person.screen());
    assert!(waits.trim_end().ends_with(" 3s"), "{waits}");
    // A second question of the same agent doesn't begin the time again.
    person.asks(Some("a1"), "r2", "make again");
    person.waits(2_000);
    let waits = row(&person.screen());
    assert!(waits.trim_end().ends_with(" 5s"), "{waits}");
    for id in ["r1", "r2"] {
        person.sees(
            None,
            json!({"type": "permission_resolved", "request_id": id, "allowed": true, "by": "person"}),
        );
    }
    // It works again, for as long as it has in all.
    assert!(person.screen().contains(" 55s"), "{}", person.screen());
}

/// Agents that were asked for together start in any order. Side by side they stand as in the conversation, each
/// with what it thinks and not with its task once more, and the last line names the key that opens them.
#[test]
fn agents_stand_side_by_side_as_they_were_asked_for() {
    let mut person = Person::with_agents(0);
    person.size = (120, 40);
    for (id, name) in [("c1", "the parser"), ("c2", "the tests"), ("c3", "the docs")] {
        let arguments = json!({"description": name, "prompt": "Look at it."}).to_string();
        let call = json!({"id": id, "name": "Task", "arguments": arguments});
        person.sees(
            None,
            json!({"type": "tool_started", "call": call, "access": {"kind": "none"}, "title": name}),
        );
    }
    for name in ["the docs", "the parser", "the tests"] {
        person.starts(name, name, "Look at it.");
    }
    person.sees(
        Some("the parser"),
        json!({"type": "reasoning_delta", "text": "First this.\n\nThe lexer is odd."}),
    );
    assert!(person.screen().contains("3 agents (ctrl+t)"), "{}", person.screen());
    let screen = person.ctrl('t');
    let names = screen.lines().find(|row| row.contains("the parser") && row.contains("the docs")).unwrap();
    let at = |name: &str| names.find(name).unwrap();
    assert!(at("the parser") < at("the tests") && at("the tests") < at("the docs"), "{screen}");
    let says = screen.lines().find(|row| row.contains("Look at it.")).unwrap();
    assert!(says.contains("The lexer is odd.") && !says.contains("First this."), "{screen}");
}

/// What has the keyboard is what is seen. The list of agents over the models, and over a list at the prompt.
#[test]
fn enter_belongs_to_the_list_that_is_seen() {
    for command in ["/model ", "/theme "] {
        let mut person = Person::with_agents(5);
        person.size = (90, 40);
        let model = |n: usize| blinkcode_tui::Choice { value: format!("a/model-{n}"), ..Default::default() };
        person.app.set_models((0..9).map(model).collect(), false);
        let behind = if command == "/model " { "model-3" } else { "contrast" };
        assert!(person.types(command).contains(behind), "{}", person.screen());
        let screen = person.ctrl('t');
        assert!(screen.contains("agent 3") && !screen.contains(behind), "{command}: {screen}");
        // Esc leaves it, and the other one is there again.
        assert!(person.press(Code::Escape).contains(behind), "{command}: {}", person.screen());
        person.ctrl('t');
        person.press(Code::Enter);
        assert_eq!(person.sent(), [], "{command}");
        assert!(person.screen().contains("Message agent 1"), "{command}: {}", person.screen());
    }
}
