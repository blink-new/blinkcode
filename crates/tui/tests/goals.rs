//! A goal and the prompts that come by themselves, on pages of their own.

mod support;

use blinkcode_protocol::Command;
use blinkcode_testkit::look::Marks as _;
use blinkcode_tui::Code;
use serde_json::{Value, json};
use support::*;

const HOUR: u64 = 3_600_000;

fn run(person: &mut Person, command: &str) -> String {
    person.types(command);
    person.press(Code::Enter)
}

fn close(screen: &str) -> String {
    screen.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn goal(rounds: u32) -> Value {
    json!({"text": "all tests pass\n\nalso on Windows", "rounds": rounds, "spent_usd": 0.5, "budget_usd": 3.0, "own_budget": true, "until": 2 * HOUR})
}

fn planned(id: &str, next: u64, when: &Value) -> Value {
    json!({"type": "scheduled", "schedule": {"id": id, "prompt": format!("prompt of {id}"), "when": when, "next": next,
        "rounds": 0, "spent_usd": 0.0, "budget_usd": 5.0}})
}

fn stops(id: &str) -> Vec<Command> {
    vec![Command::Schedule { words: format!("stop {id}") }]
}

/// F-0269: a session with nothing but a goal that rests says so, though nothing was said in it yet.
#[test]
fn a_goal_that_rests_has_its_row_before_anything_was_said() {
    let mut person = Person::new();
    let ended = json!({"type": "goal_ended", "goal": goal(0), "end": "stopped", "reason": "the program was closed",
        "proved": false});
    person.sees(None, json!({"type": "goal", "goal": goal(0)}));
    person.sees(None, ended);
    let screen = close(&person.screen());
    assert!(
        screen.contains("Goal all tests pass") && screen.contains("rests /goal go on continues it"),
        "{screen}"
    );
}

/// F-0270: the row of a loop stands above the prompt. The prompt and what is below it stay where they are when the row
/// comes, while a round runs, and when it goes.
#[test]
fn the_row_of_a_loop_moves_nothing_below_it() {
    for (cols, rows) in [(120, 36), (60, 24), (60, 16)] {
        let mut person = Person::with_agents(0);
        person.size = (cols, rows);
        person.turn_ends();
        person.types("half a thought");
        let foot = |person: &mut Person| {
            let screen = person.screen();
            let at = screen.lines().position(|row| row.contains("half a thought")).unwrap();
            let below = screen.lines().skip(at).map(|row| row.trim_end().to_owned()).collect::<Vec<_>>();
            (at, below, screen.contains("Loop") && screen.contains("prompt of s1"))
        };
        let before = foot(&mut person);
        let every = json!({"kind": "every", "seconds": 300});
        person.sees(None, planned("s1", HOUR, &every));
        let with_row = foot(&mut person);
        assert!(with_row.2 && !before.2, "{}", person.screen());
        assert_eq!((with_row.0, &with_row.1), (before.0, &before.1), "{cols}x{rows}");
        person.sees(None, json!({"type": "turn_started", "turn": 2}));
        let at_work = foot(&mut person);
        assert_eq!((at_work.0, at_work.2), (before.0, true), "{}", person.screen());
        person.turn_ends();
        person.sees(
            None,
            json!({"type": "unscheduled", "id": "s1", "reason": "you ended it", "by_person": true}),
        );
        let after = foot(&mut person);
        assert_eq!((after.0, &after.1), (before.0, &before.1), "{cols}x{rows}");
    }
}

/// F-0269: `/goal` alone shows all of it, its time moves on, and Esc closes the page and not the work. One key
/// stops the goal, and one lets it go on.
#[test]
fn the_page_of_a_goal() {
    let mut person = Person::with_agents(0);
    run(&mut person, "/goal");
    assert!(person.screen().contains("There is no goal."), "{}", person.screen());
    person.turn_ends();
    person.sees(None, json!({"type": "goal", "goal": goal(0)}));
    let page = close(&run(&mut person, "/goal"));
    assert!(page.contains("Goal comes after this turn"), "as the row says: {page}");
    person.press(Code::Escape);
    person.sees(None, json!({"type": "turn_started", "turn": 2}));
    let page = close(&run(&mut person, "/goal"));
    assert!(page.contains("Goal round 1") && page.contains("also on Windows"), "{page}");
    assert!(page.contains("Budget $0.50 of $3.00") && page.contains("s of 2h"), "{page}");
    person.waits(61_000);
    let later = close(&person.screen());
    assert!(later.contains("Time 1m 0"), "{later}");
    person.press(Code::Escape);
    assert_eq!(person.sent(), []);

    let does = |person: &mut Person, key: char, words: &str| {
        run(person, "/goal");
        person.press(Code::Char(key));
        assert_eq!(person.sent(), [], "nobody can have read it");
        person.waits(2_000);
        person.press(Code::Char(key));
        assert_eq!(person.sent(), [Command::Goal { words: words.to_owned() }]);
        person.press(Code::Escape);
    };
    does(&mut person, 's', "stop");
    let why = "you stopped it";
    person.sees(
        None,
        json!({"type": "goal_ended", "goal": goal(1), "end": "stopped", "reason": why, "proved": false}),
    );
    let page = close(&run(&mut person, "/goal"));
    assert!(page.contains("Goal 1 round") && page.contains("Rests you stopped it"), "{page}");
    assert!(page.contains("g go on") && !page.contains("Time ") && !page.contains("s stop"), "{page}");
    person.press(Code::Escape);
    does(&mut person, 'g', "go on");
}

/// F-0271: `x` takes away the marked one, but never one that has just come under the mark because another went
/// away by itself. Enter shows the whole prompt when it is cut, and does nothing else.
#[test]
fn only_what_could_be_read_is_taken_away() {
    let mut person = Person::with_agents(0);
    run(&mut person, "/schedule");
    assert!(person.screen().contains("Nothing is planned."));
    let once = json!({"kind": "once"});
    for (at, id) in ["s1", "s2", "s3", "s4"].iter().enumerate() {
        person.sees(None, planned(id, HOUR * (at as u64 + 1), &once));
    }
    let gone = |id: &str| json!({"type": "unscheduled", "id": id, "reason": "its time has come"});
    let page = run(&mut person, "/schedule");
    assert!(
        page.contains("Planned prompts") && page.marks("prompt of s1") && page.contains("prompt of s4"),
        "{page}"
    );
    person.press(Code::Char('x'));
    assert_eq!(person.sent(), [], "nobody can have read it");

    person.press(Code::Down);
    person.waits(2_000);
    person.sees(None, gone("s1"));
    assert!(person.screen().marks("prompt of s2"), "the mark stays with its plan: {}", person.screen());
    person.press(Code::Char('x'));
    assert_eq!(person.sent(), [], "the list has just changed");
    person.waits(2_000);
    person.press(Code::Enter);
    assert_eq!(person.sent(), []);
    person.waits(2_000);
    person.press(Code::Char('x'));
    assert_eq!(person.sent(), stops("s2"));
    person
        .sees(None, json!({"type": "unscheduled", "id": "s2", "reason": "you ended it", "by_person": true}));
    assert!(person.screen().marks("prompt of s3"));
    person.press(Code::Char('x'));
    assert_eq!(person.sent(), [], "s3 has only just come under the mark");
    person.press(Code::Escape);

    let long = format!("{} and the very last word", "tell me more ".repeat(20));
    let mut plan = planned("s5", HOUR, &once);
    plan["schedule"]["prompt"] = long.into();
    person.sees(None, plan);
    let page = run(&mut person, "/schedule");
    assert!(page.marks("tell me more") && page.contains("enter show all"), "{page}");
    assert!(!page.contains("very last word"), "{page}");
    person.waits(2_000);
    let page = person.press(Code::Enter);
    assert!(page.contains("very last word") && person.sent().is_empty(), "{page}");
}

/// F-0270: `/loop` alone shows the loops and nothing else.
#[test]
fn the_page_of_the_loops() {
    let mut person = Person::with_agents(0);
    person.sees(None, planned("s1", HOUR, &json!({"kind": "once"})));
    run(&mut person, "/loop");
    assert!(person.screen().contains("No loop runs."));
    person.sees(None, planned("s2", HOUR, &json!({"kind": "every", "seconds": 300})));
    let page = run(&mut person, "/loop");
    assert!(page.contains("Loops") && page.contains("prompt of s2") && page.contains("every 5m"), "{page}");
    assert!(!page.contains("prompt of s1"), "{page}");
}

#[test]
fn they_can_be_read_in_every_window() {
    for size in [(200, 60), (80, 24), (60, 24), (40, 12), (20, 6), (10, 3), (3, 2), (1, 1)] {
        let mut person = Person::with_agents(0);
        person.size = size;
        person.sees(None, json!({"type": "goal", "goal": goal(1)}));
        person.sees(None, planned("s1", HOUR, &json!({"kind": "own_pace"})));
        for command in ["/goal", "/schedule", "/loop"] {
            run(&mut person, command);
            person.press(Code::Escape);
        }
    }
}
