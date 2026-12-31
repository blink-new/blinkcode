//! The lists at the prompt: where they open, and what stands below them.

mod support;

use blinkcode_tui::{Code, CustomCommand};
use support::*;

const KEYS: &str = "↑↓ move    enter choose    esc back";

/// 2F20: a list to choose from says how. In a low window all that can be chosen goes first. The one that completes a word
/// in a sentence has no such row.
#[test]
fn a_list_to_choose_from_has_its_keys() {
    for command in ["/mode ", "/theme ", "/effort ", "/view ", "/statusline "] {
        for size in [(80, 24), (100, 30), (120, 50)] {
            for has_talked in [false, true] {
                let mut person = if has_talked { Person::with_agents(0) } else { Person::new() };
                person.size = size;
                let screen = person.types(command);
                let has_all = !screen.contains("more ↓");
                assert!(
                    screen.contains(KEYS) || size.1 == 24 && has_all,
                    "{command} {size:?} {has_talked}\n{screen}"
                );
                // The same place while it gets shorter, and nothing to move to when nothing fits.
                let is_there = screen.contains("esc back");
                let screen = person.types("zzzz");
                assert!(!screen.contains("enter choose"), "{command}\n{screen}");
                assert_eq!(screen.contains("esc back"), is_there, "{command}\n{screen}");
            }
        }
    }
    let mut person = Person::new();
    person.size = (80, 24);
    assert!(!person.types("/").contains("enter choose"));
}

/// 2K8: on the first screen a list opens below the prompt as soon as there is room for a few of its rows, and covers
/// neither the name nor the prompt.
#[test]
fn a_list_opens_where_there_is_room() {
    let named = |n: usize| CustomCommand {
        name: format!("mine-{n:02}"),
        argument: String::new(),
        description: "x".into(),
    };
    for height in 20..50 {
        for typed in ["/", "/mode ", "/mine"] {
            let mut person = Person::new();
            person.app.set_commands((0..30).map(named).collect());
            person.size = (80, height);
            let before = person.screen();
            let prompt = |screen: &str| screen.lines().position(|row| row.contains('›')).unwrap();
            let above: Vec<&str> = before.lines().take(prompt(&before)).collect();
            let screen = person.types(typed);
            // From a height of 24 rows on there is room below. In a lower window it opens above.
            if height >= 24 {
                let is_there = |row: &str| row.contains('›') && row.contains(typed.trim());
                assert!(screen.lines().nth(above.len()).is_some_and(is_there), "{height} {typed}\n{screen}");
                let is_same = screen.lines().zip(&above).all(|(now, before)| now == *before);
                assert!(is_same, "it covers the head at {height} with {typed}\n{screen}");
            }
            // The marked one is always there, however far somebody goes.
            for _ in 0..12 {
                person.press(Code::Down);
            }
            let screen = person.screen();
            assert!(
                screen.lines().filter(|row| row.contains('›')).count() >= 2,
                "{height} {typed}\n{screen}"
            );
        }
    }
}
