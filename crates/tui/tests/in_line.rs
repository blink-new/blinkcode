//! What somebody writes while the agent works: it waits over the prompt, and there it can be changed, moved, removed and
//! read at once. Nothing of it is ever lost, and nothing goes out twice.

#![allow(clippy::unwrap_used, reason = "only tests use this")]

mod support;

use std::collections::VecDeque;

use blinkcode_protocol::{Command, Part};
use blinkcode_testkit::look::Marks as _;
use blinkcode_tui::{Code, Effect, Input, Key, Look, Mouse, MouseKind};
use serde_json::{Value, json};
use support::*;

/// The engine, as far as it is about what it hasn't read. It carries orders out one by one, whenever the test lets it.
struct Engine {
    person: Person,
    orders: VecDeque<Command>,
    unread: Vec<Vec<Part>>,
    /// Everything the model has read.
    read: Vec<String>,
    works: bool,
    hurried: usize,
    turn: u64,
}

fn text_of(parts: &[Part]) -> String {
    let texts =
        parts.iter().filter_map(|part| if let Part::Text { text } = part { Some(&**text) } else { None });
    texts.collect::<Vec<_>>().join("\n")
}

impl Engine {
    /// A turn runs.
    fn at_work() -> Self {
        let mut person = Person::with_agents(0);
        person.size = (80, 24);
        person.sent();
        Self {
            person,
            orders: VecDeque::new(),
            unread: Vec::new(),
            read: Vec::new(),
            works: true,
            hurried: 0,
            turn: 1,
        }
    }

    fn sees(&mut self, event: Value) {
        self.person.sees(None, event);
        self.orders.extend(self.person.sent());
    }

    fn press(&mut self, key: impl Into<Key>) -> String {
        let screen = self.person.press(key);
        self.orders.extend(self.person.sent());
        screen
    }

    fn write(&mut self, words: &str, key: impl Into<Key>) -> String {
        self.person.types(words);
        self.press(key)
    }

    /// Carries out the oldest order. False when there is none.
    fn step(&mut self) -> bool {
        let Some(order) = self.orders.pop_front() else { return false };
        match order {
            Command::Prompt { parts } => {
                self.unread.push(parts);
                if !self.works {
                    self.begins();
                    self.reads();
                }
            }
            Command::ChangeUnread { request_id, was, now, .. } => {
                let changed = self.unread == was;
                if changed {
                    self.unread = now;
                }
                let prompts = self.unread.clone();
                self.sees(json!({"type": "unread", "request_id": request_id, "changed": changed, "prompts": prompts}));
            }
            Command::ReadNow { .. } => {
                self.hurried += 1;
                self.reads();
            }
            Command::Interrupt if self.works => {
                let prompts = std::mem::take(&mut self.unread);
                if !prompts.is_empty() {
                    self.sees(json!({"type": "prompts_returned", "prompts": prompts}));
                }
                self.ends("interrupted");
            }
            _ => {}
        }
        true
    }

    fn settle(&mut self) -> String {
        while self.step() {}
        self.person.screen()
    }

    fn begins(&mut self) {
        (self.works, self.turn) = (true, self.turn + 1);
        let turn = self.turn;
        self.sees(json!({"type": "turn_started", "turn": turn}));
    }

    /// The step is over, and the model reads everything that is there.
    fn reads(&mut self) {
        let parts: Vec<Part> = std::mem::take(&mut self.unread).into_iter().flatten().collect();
        if self.works && !parts.is_empty() {
            self.read.push(text_of(&parts));
            self.sees(json!({"type": "message_added", "message": {"role": "user", "parts": parts}}));
        }
    }

    fn ends(&mut self, outcome: &str) {
        self.works = false;
        let turn = self.turn;
        self.sees(json!({"type": "turn_finished", "turn": turn, "outcome": outcome, "duration_ms": 900}));
        if !self.unread.is_empty() {
            self.begins();
            self.reads();
        }
    }

    /// The rows over the prompt, without what stands behind them.
    fn rows(&mut self) -> Vec<String> {
        let screen = self.person.screen();
        let rows: Vec<&str> = screen.lines().collect();
        let Some(first) = rows.iter().position(|row| row.contains("Waiting  ")) else { return Vec::new() };
        let rest = rows[first..].iter().take_while(|row| !row.trim().is_empty());
        let words = |row: &&str| {
            let cells: String = row.chars().skip(22).collect();
            cells.split("   ").next().unwrap_or_default().trim().to_owned()
        };
        rest.map(words).collect()
    }
}

fn shift(code: Code) -> Key {
    Key { shift: true, ..Key::new(code) }
}

const NOW: Key = Key { ctrl: true, ..Key::new(Code::Enter) };

fn three() -> Engine {
    let mut engine = Engine::at_work();
    for words in ["one", "two", "three"] {
        engine.write(words, Code::Enter);
    }
    engine.settle();
    engine
}

/// F-0201: one that waits is what Up brings back. It is changed and goes to where it was.
#[test]
fn one_that_waits_comes_into_the_prompt() {
    let mut engine = Engine::at_work();
    engine.write("fix the tests", Code::Enter);
    engine.settle();
    engine.press(Code::Up);
    let screen = engine.settle();
    assert!(screen.marks("fix the tests") && !screen.contains("Waiting"), "{screen}");
    assert_eq!(engine.unread, Vec::<Vec<Part>>::new(), "nobody reads it while it is changed");
    engine.write(" and the docs", Code::Enter);
    let screen = engine.settle();
    assert_eq!(engine.rows(), ["fix the tests and the docs"], "{screen}");
    engine.reads();
    assert_eq!(engine.read, ["fix the tests and the docs"]);
}

/// Several of them: the keys go through the rows, and each does with the marked one what it says.
#[test]
fn several_are_a_list() {
    let mut engine = three();
    let screen = engine.press(Code::Up);
    assert!(screen.contains("enter edit    delete remove    shift+↑↓ move"), "{screen}");
    // The second one is changed, and comes back between the other two.
    engine.press(Code::Up);
    engine.press(Code::Enter);
    assert!(engine.settle().marks("two"), "{}", engine.person.screen());
    assert_eq!(engine.rows(), ["one", "three"]);
    engine.write("!", Code::Enter);
    engine.settle();
    assert_eq!(engine.rows(), ["one", "two!", "three"]);

    // The last one goes up, past the second.
    engine.press(Code::Up);
    engine.press(shift(Code::Up));
    engine.settle();
    assert_eq!(engine.rows(), ["one", "three", "two!"]);
    // The mark went with it. It is removed, and Ctrl+Y has it.
    engine.press(Code::Backspace);
    let screen = engine.settle();
    assert!(screen.contains("Removed    ctrl+y to the prompt"), "{screen}");
    assert_eq!(engine.rows(), ["one", "two!"]);
    engine.press(Code::Escape);
    assert!(engine.person.ctrl('y').marks("three"), "{}", engine.person.screen());
    assert_eq!(engine.sent_to_stop(), 0, "Esc only left the list");
    engine.reads();
    assert_eq!(engine.read, ["one\ntwo!"]);
}

/// Ctrl+Y brings a removed one into the prompt as it was, and what stands there is neither lost nor mixed with it.
#[test]
fn a_removed_one_comes_back_beside_what_is_written() {
    for (words, key) in
        [("three", Code::Enter), ("three", Code::Tab), ("!ls", Code::Enter), ("/new", Code::Enter)]
    {
        let removed = || {
            let mut engine = Engine::at_work();
            engine.write("one", Code::Enter);
            engine.person.types(words);
            if words.starts_with('!') {
                engine.person.ctrl('x');
            }
            engine.press(key);
            engine.person.types("half a thought");
            engine.press(Code::Up);
            engine.press(Code::Delete);
            engine.settle();
            engine.press(Code::Escape);
            assert_eq!(engine.rows(), ["one"], "{words}");
            let screen = engine.press(Key { ctrl: true, ..Key::new(Code::Char('y')) });
            assert!(!screen.contains("half a thought"), "{screen}");
            let says = "enter put it back, then your draft";
            assert!(screen.contains(says) && !screen.contains("Draft saved"), "{screen}");
            engine
        };
        // Enter puts it where it was, and the other words are in the prompt again.
        let mut engine = removed();
        engine.press(Code::Enter);
        let screen = engine.settle();
        assert_eq!(engine.rows(), ["one", words], "{screen}");
        assert!(screen.marks("half a thought"), "{screen}");

        // It can be changed before.
        let mut engine = removed();
        engine.write(" -a", Code::Enter);
        engine.settle();
        assert_eq!(engine.rows(), ["one".to_owned(), format!("{words} -a")]);

        // Esc leaves it removed, and it can come once more.
        let mut engine = removed();
        engine.press(Code::Escape);
        let screen = engine.settle();
        assert!(engine.rows() == ["one"] && screen.marks("half a thought"), "{screen}");
        engine.press(Key { ctrl: true, ..Key::new(Code::Char('y')) });
        engine.press(Code::Enter);
        engine.settle();
        assert_eq!(engine.rows(), ["one", words]);
        assert!(engine.works && engine.read.is_empty());
    }
}

/// The turn has ended meanwhile. So Enter sends it, once, and Esc sends nothing.
#[test]
fn a_removed_one_comes_back_after_the_turn() {
    for key in [Code::Enter, Code::Escape] {
        let mut engine = three();
        engine.press(Code::Up);
        engine.press(Code::Delete);
        engine.settle();
        engine.press(Code::Escape);
        engine.reads();
        engine.ends("done");
        engine.person.types("half a thought");
        engine.press(Key { ctrl: true, ..Key::new(Code::Char('y')) });
        engine.press(key);
        let screen = engine.settle();
        if key == Code::Enter {
            assert_eq!(engine.read, ["one\ntwo", "three"]);
            assert!(screen.marks("half a thought"), "{screen}");
        } else {
            assert_eq!(engine.read, ["one\ntwo"]);
            let is_whole = |row: &str| row.trim_end().ends_with("Draft saved    esc restore");
            assert!(screen.marks("three") && screen.lines().any(is_whole), "{screen}");
            assert!(engine.press(Code::Escape).marks("half a thought"), "{}", engine.person.screen());
        }
    }
}

/// What is cut after that is what Ctrl+Y brings, as ever.
#[test]
fn a_later_cut_comes_before_a_removed_one() {
    let mut engine = three();
    engine.press(Code::Up);
    engine.press(Code::Delete);
    engine.settle();
    engine.press(Code::Escape);
    engine.person.types("cut me");
    engine.person.ctrl('u');
    let screen = engine.person.ctrl('y');
    assert!(screen.marks("cut me") && !screen.contains("three"), "{screen}");
}

impl Engine {
    fn sent_to_stop(&self) -> usize {
        self.orders.iter().filter(|order| **order == Command::Interrupt).count()
    }
}

/// Up from the first one brings all of them, in their order, before what stands in the prompt.
#[test]
fn all_of_them_at_once() {
    let mut engine = three();
    engine.write("for later", Code::Tab);
    engine.person.types("half a tho");
    for _ in 0..5 {
        engine.press(Code::Up);
    }
    let screen = engine.settle();
    assert!(!screen.contains("Waiting"), "{screen}");
    engine.press(Code::Enter);
    engine.settle();
    engine.reads();
    assert_eq!(engine.read, ["one\ntwo\nthree\nfor later\nhalf a tho"]);
}

/// Between "read at the next step" and "after this turn" one press of the key is one step.
#[test]
fn what_is_for_later_can_come_sooner() {
    let mut engine = Engine::at_work();
    engine.write("soon", Code::Enter);
    engine.write("later", Code::Tab);
    engine.settle();
    engine.press(Code::Up);
    engine.press(shift(Code::Up));
    engine.settle();
    assert_eq!(engine.unread.len(), 2, "it is for the next step now");
    engine.press(shift(Code::Down));
    engine.settle();
    assert_eq!((engine.unread.len(), engine.rows()), (1, vec!["soon".to_owned(), "later".to_owned()]));
}

/// The mouse: a click marks one, a second one brings it into the prompt, and one on the word for when changes that.
#[test]
fn a_click_does_what_the_keys_do() {
    let mut engine = Engine::at_work();
    engine.write("soon", Code::Enter);
    engine.write("later", Code::Tab);
    let click = |engine: &mut Engine, words: &str| {
        let screen = engine.settle();
        let (row, line) = screen.lines().enumerate().find(|(_, line)| line.contains(words)).unwrap();
        let col = line[..line.find(words).unwrap()].chars().count();
        for kind in [MouseKind::Press, MouseKind::Release] {
            engine.person.app.input(Input::Mouse(Mouse { kind, col, row }));
        }
        engine.orders.extend(engine.person.sent());
        engine.settle()
    };
    click(&mut engine, "after this turn");
    assert_eq!(engine.unread.len(), 2);
    click(&mut engine, "after this answer");
    assert_eq!((engine.unread.len(), engine.rows()), (1, vec!["later".to_owned(), "soon".to_owned()]));
    assert!(click(&mut engine, "soon").contains("enter edit"));
    assert!(click(&mut engine, "soon").marks("soon"));
    assert_eq!(engine.rows(), ["later"]);
    // The keys named there can be clicked as well.
    click(&mut engine, "put it back");
    engine.press(Code::Enter);
    engine.settle();
    assert!(!click(&mut engine, "soon").contains("put it back"));
    assert!(click(&mut engine, "delete remove").contains("Removed"));
    assert_eq!(engine.rows(), ["later"]);
    // The mark has gone on to the one that is left.
    assert!(!click(&mut engine, "esc back").contains("enter edit"));
    // A small window has no room for this one.
    engine.person.size = (120, 40);
    click(&mut engine, "later");
    click(&mut engine, " now");
    assert_eq!(engine.hurried, 1);
}

/// Read in the meantime: it leaves the list, nothing is taken back, and it is said.
#[test]
fn what_was_read_meanwhile_stays_read() {
    let mut engine = three();
    engine.press(Code::Up);
    engine.press(Code::Enter);
    // The step ends before the engine hears of it.
    engine.reads();
    let screen = engine.settle();
    assert!(screen.contains("has read it already") && !screen.contains("Waiting"), "{screen}");
    assert!(engine.read == ["one\ntwo\nthree"] && engine.unread.is_empty());
    engine.press(Code::Enter);
    engine.settle();
    assert_eq!(engine.read.len(), 1, "and it doesn't go out again");
}

/// What is typed while the engine is asked waits for its answer, and nothing of it goes astray.
#[test]
fn keys_wait_for_the_answer() {
    let mut engine = Engine::at_work();
    engine.write("old", Code::Enter);
    engine.settle();
    engine.press(Code::Up);
    engine.write(" and new", Code::Enter);
    engine.settle();
    assert_eq!(engine.rows(), ["old and new"]);
}

/// Esc leaves the one that is changed as it was. When its words were deleted, it is gone.
#[test]
fn esc_while_one_is_changed() {
    let mut engine = three();
    engine.press(Code::Up);
    engine.press(Code::Enter);
    engine.settle();
    engine.person.types(" no");
    engine.press(Code::Escape);
    engine.settle();
    assert_eq!(engine.rows(), ["one", "two", "three"]);
    engine.press(Code::Up);
    engine.press(Code::Enter);
    engine.settle();
    engine.person.ctrl('u');
    engine.press(Code::Enter);
    engine.settle();
    assert_eq!((engine.rows(), engine.works), (vec!["one".to_owned(), "two".to_owned()], true));
}

/// The turn ends while one is changed: those behind it wait for it, Enter sends it, and Esc sends nothing.
#[test]
fn the_turn_ends_while_one_is_changed() {
    for key in [Code::Enter, Code::Escape] {
        let mut engine = Engine::at_work();
        engine.write("first", Code::Tab);
        engine.write("second", Code::Tab);
        engine.press(Code::Up);
        engine.press(Code::Up);
        engine.press(Code::Enter);
        engine.ends("done");
        engine.settle();
        assert_eq!(engine.read, Vec::<String>::new(), "{key:?}");
        engine.write("!", key);
        let screen = engine.settle();
        if key == Code::Enter {
            assert_eq!(engine.read, ["first!"]);
            engine.ends("done");
            engine.settle();
            assert_eq!(engine.read, ["first!", "second"]);
        } else {
            assert!(
                engine.read.is_empty() && screen.marks("first!") && screen.contains("second"),
                "{screen}"
            );
        }
    }
}

/// An engine that never answers holds nobody up for long, and nothing is lost by that.
#[test]
fn an_engine_that_does_not_answer() {
    let mut engine = Engine::at_work();
    engine.write("one", Code::Enter);
    engine.settle();
    engine.press(Code::Up);
    engine.orders.clear();
    engine.person.types("x");
    engine.person.waits(10_000);
    let screen = engine.write("y", Code::Enter);
    engine.settle();
    assert_eq!(engine.unread.len(), 2, "{screen}");
    assert!(screen.contains("xy") && screen.contains("one"), "{screen}");
}

/// F-0202: Ctrl+Enter, and what does the same in every terminal. With an empty prompt it is for what waits.
#[test]
fn at_once() {
    let mut engine = Engine::at_work();
    engine.write("first", Code::Enter);
    engine.write("now", NOW);
    engine.settle();
    assert_eq!((engine.read.as_slice(), engine.hurried), (&["first\nnow".to_owned()][..], 1));

    engine.write("another", Code::Enter);
    engine.person.ctrl('x');
    engine.person.ctrl('s');
    engine.orders.extend(engine.person.app.take_commands());
    engine.settle();
    assert_eq!((engine.read.last().unwrap().as_str(), engine.hurried), ("another", 2));

    engine.write("was for later", Code::Tab);
    engine.press(NOW);
    engine.settle();
    assert_eq!((engine.read.last().unwrap().as_str(), engine.hurried), ("was for later", 3));
    engine.press(NOW);
    engine.settle();
    assert_eq!(engine.hurried, 3, "nothing waits, so nothing is hurried");
}

/// Ctrl+X Enter keeps a message for after this turn, as Tab does.
#[test]
fn ctrl_x_enter_waits_for_the_end() {
    let mut engine = Engine::at_work();
    engine.person.types("after that");
    engine.person.ctrl('x');
    let screen = engine.press(Code::Enter);
    assert!(engine.orders.is_empty() && screen.contains("after this turn"), "{screen}");
    engine.ends("done");
    engine.settle();
    assert_eq!(engine.read, ["after that"]);
}

/// The keys for it name what this terminal really sends.
#[test]
fn a_key_is_named_only_where_it_works() {
    let mut engine = Engine::at_work();
    engine.person.size = (120, 40);
    assert!(engine.person.types("x").contains("enter next step    ctrl+x ctrl+s now    tab after this"));
    engine.person.app.tells_ctrl_enter();
    let screen = engine.person.screen();
    assert!(screen.contains("enter next step    ctrl+enter now    tab after this"), "{screen}");
}

/// Commands and lines for the shell wait as well, and then each goes after the one before it.
#[test]
fn commands_wait_in_their_order() {
    let mut engine = Engine::at_work();
    engine.person.types("!touch a");
    engine.person.ctrl('x');
    engine.press(Code::Enter);
    engine.write("say hi", Code::Tab);
    let screen = engine.write("/new", Code::Enter);
    assert!(screen.contains("leaves this session"), "{screen}");
    assert!(engine.orders.is_empty(), "{:?}", engine.orders);
    engine.ends("done");
    let Some(Command::RunOwn(own)) = engine.orders.pop_front() else { panic!("{:?}", engine.orders) };
    assert!(own.line() == "touch a" && engine.orders.is_empty(), "the next one waits for it");
    let id = own.id().to_owned();
    engine.sees(json!({"type": "own_started", "id": id, "command": "touch a"}));
    engine.sees(json!({"type": "own_finished", "id": id, "how": "ended", "exit_code": 0, "output": "", "duration_ms": 5}));
    engine.settle();
    assert_eq!(engine.read, ["say hi"]);
    let leaves = |engine: &mut Engine| {
        engine.person.app.take_effects().iter().any(|effect| matches!(effect, Effect::Switch(None)))
    };
    assert!(!leaves(&mut engine), "the turn still runs");
    engine.ends("done");
    assert!(leaves(&mut engine));
}

/// A server runs for ever. So the row says that it waits for that, and what ends it.
#[test]
fn what_waits_for_a_command_says_so() {
    let mut engine = Engine::at_work();
    engine.ends("done");
    engine.write("!npm run dev", Code::Enter);
    let Some(Command::RunOwn(own)) = engine.orders.pop_front() else { panic!("{:?}", engine.orders) };
    let id = own.id().to_owned();
    engine.sees(json!({"type": "own_started", "id": id, "command": "npm run dev"}));
    let screen = engine.write("/new", Code::Enter);
    assert!(screen.contains("after npm run dev, esc stops it") && !screen.contains("this turn"), "{screen}");
    engine.press(Code::Escape);
    assert_eq!(engine.orders.pop_front(), Some(Command::Stop { id: id.clone() }));
    let end = json!({"type": "own_finished", "id": id, "how": "stopped", "output": "", "duration_ms": 5});
    engine.sees(end);
    let effects = engine.person.app.take_effects();
    assert!(effects.iter().any(|effect| matches!(effect, Effect::Switch(None))), "{effects:?}");
}

/// Somebody who sends with Ctrl+Enter writes new lines with Enter, and the screen names their key.
#[test]
fn enter_can_write_a_new_line() {
    let mut engine = Engine::at_work();
    engine.person.size = (120, 40);
    engine.person.app.set_shortcuts(r#"{"enter": "new-line", "ctrl+enter": "send"}"#);
    engine.person.types("one");
    engine.press(Code::Enter);
    let screen = engine.person.types("two");
    assert!(engine.orders.is_empty() && screen.contains("ctrl+enter next step"), "{screen}");
    engine.press(Key { ctrl: true, ..Key::new(Code::Enter) });
    engine.settle();
    engine.reads();
    assert_eq!(engine.read, ["one\ntwo"]);
}

/// After a stop all of it stands in the prompt, in its order, and one more Enter sends it.
#[test]
fn esc_brings_all_of_it_back() {
    for outcome in ["interrupted", "failed"] {
        let mut engine = Engine::at_work();
        engine.write("sent", Code::Enter);
        engine.write("for later", Code::Tab);
        engine.settle();
        if outcome == "interrupted" {
            engine.press(Code::Escape);
            engine.settle();
        } else {
            // The turn ends first, and then the engine gives back what it hasn't read.
            let prompts = std::mem::take(&mut engine.unread);
            engine.ends("failed");
            engine.sees(json!({"type": "prompts_returned", "prompts": prompts}));
        }
        let screen = engine.person.screen();
        assert!(screen.contains("enter send    ctrl+c clear") && !screen.contains("Waiting"), "{screen}");
        assert_eq!(engine.read, Vec::<String>::new(), "nothing goes out by itself");
        engine.press(Code::Enter);
        engine.settle();
        assert_eq!(engine.read, ["sent\nfor later"], "{outcome}");
    }
}

/// A command that waited is no word for the model. Alone it stands in the prompt as what it is.
#[test]
fn a_command_never_becomes_a_message() {
    for alone in [false, true] {
        let mut engine = Engine::at_work();
        if !alone {
            engine.write("for later", Code::Tab);
        }
        engine.write("/new", Code::Enter);
        engine.press(Code::Escape);
        let screen = engine.settle();
        assert!(alone || screen.marks("for later") && screen.contains("Won't run: /new"), "{screen}");
        assert!(!alone || screen.marks("/new"), "{screen}");
        engine.press(Code::Enter);
        engine.settle();
        assert_eq!(engine.read.len(), usize::from(!alone), "{:?}", engine.read);
        assert!(!engine.read.concat().contains("/new"));
    }
}

/// With `whileWorking.enter` set to `queue`, Enter and Tab change places.
#[test]
fn enter_can_wait_instead() {
    let mut engine = Engine::at_work();
    engine.person.app.set_look(Look { enter_waits: true, ..Look::default() });
    engine.write("later", Code::Enter);
    assert!(engine.orders.is_empty());
    engine.write("sooner", Code::Tab);
    engine.settle();
    engine.reads();
    assert_eq!(engine.read, ["sooner"]);
    engine.ends("done");
    engine.settle();
    assert_eq!(engine.read, ["sooner", "later"]);
}

/// Enter means "after this turn" for what is being written, and still takes what is marked everywhere else.
#[test]
fn another_meaning_of_enter_is_only_for_the_prompt() {
    let mut engine = Engine::at_work();
    engine.person.app.set_shortcuts(r#"{"enter": "send-later"}"#);
    engine.write("later", Code::Enter);
    assert!(engine.orders.is_empty() && engine.rows() == ["later"]);
    engine.write("another", Code::Tab);
    engine.press(Code::Up);
    let screen = engine.press(Code::Enter);
    assert!(screen.marks("another"), "the list takes it: {screen}");
    engine.press(Code::Escape);
    engine.person.types("/the");
    let screen = engine.press(Code::Enter);
    assert!(screen.contains("dark"), "a list over the prompt takes it: {screen}");
}

fn asks(engine: &mut Engine) {
    engine.person.asks(None, "r1", "rm -rf build");
    engine.person.screen();
}

fn answers(engine: &Engine) -> usize {
    engine.orders.iter().filter(|order| matches!(order, Command::Permission { .. })).count()
}

/// An Enter that is meant for a message never says yes to a question that came up meanwhile: in the middle of a word,
/// over the list of what waits, over one that is changed, and before the engine has answered.
#[test]
fn a_question_takes_no_enter_that_was_for_a_message() {
    for pause in [0, 200, 600, 2_900, 60_000] {
        let mut engine = Engine::at_work();
        engine.person.types("also check the do");
        asks(&mut engine);
        engine.person.types("cs");
        engine.person.waits(pause);
        engine.person.screen();
        engine.press(Code::Enter);
        assert_eq!(answers(&engine), 0, "{pause}");
        engine.settle();
        assert_eq!(
            engine.unread.iter().map(|parts| text_of(parts)).collect::<Vec<_>>(),
            ["also check the docs"]
        );

        for is_changed in [false, true] {
            let mut engine = three();
            engine.press(Code::Up);
            if is_changed {
                engine.press(Code::Enter);
                engine.settle();
            }
            engine.person.waits(10_000);
            asks(&mut engine);
            engine.person.waits(pause);
            engine.person.screen();
            engine.press(Code::Enter);
            assert_eq!(answers(&engine), 0, "{pause} {is_changed}: {}", engine.person.screen());
        }

        let mut engine = Engine::at_work();
        engine.write("one", Code::Enter);
        engine.settle();
        engine.press(Code::Up);
        engine.person.types("1");
        engine.press(Code::Enter);
        asks(&mut engine);
        engine.person.waits(pause.min(4_000));
        engine.person.screen();
        engine.settle();
        assert_eq!(answers(&engine), 0, "{pause}: {}", engine.person.screen());
    }
}

/// Three rows and no more, with the mark always among them, and what is hidden is counted.
#[test]
fn a_long_line_takes_three_rows() {
    let mut engine = Engine::at_work();
    for n in 0..7 {
        engine.write(&format!("message {n}"), Code::Enter);
    }
    let screen = engine.settle();
    assert!(
        screen.contains("message 2") && !screen.contains("message 3") && screen.contains("4 more"),
        "{screen}"
    );
    engine.press(Code::Up);
    let screen = engine.person.screen();
    assert!(screen.contains("message 6") && !screen.contains("message 3"), "{screen}");
}

/// The window closes while something waits: what the engine has is in its file, and the rest is a draft.
#[test]
fn what_waits_here_is_kept_when_somebody_leaves() {
    let mut engine = Engine::at_work();
    engine.write("for later", Code::Tab);
    engine.person.app.take_effects();
    for _ in 0..3 {
        engine.person.ctrl('d');
    }
    let kept: Vec<String> = kept_drafts(&mut engine.person);
    assert!(kept.len() == 1 && kept[0].contains("for later"), "{kept:?}");
}

fn kept_drafts(person: &mut Person) -> Vec<String> {
    let effects = person.app.take_effects().into_iter();
    effects
        .filter_map(|effect| match effect {
            Effect::KeepDraft { draft, .. } => Some(serde_json::to_string(&draft).unwrap()),
            _ => None,
        })
        .collect()
}

/// Whatever somebody does, and whenever the model reads: each message is read once, or stands in the prompt, or is a
/// saved draft. A few thousand ways through it, the same ones every time.
#[test]
fn nothing_is_lost_and_nothing_goes_out_twice() {
    for seed in 1..120_u64 {
        let mut dice = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let mut roll = |sides: u64| {
            dice ^= dice << 13;
            dice ^= dice >> 7;
            dice ^= dice << 17;
            dice % sides
        };
        let mut engine = Engine::at_work();
        let (mut written, mut kept) = (0, Vec::new());
        let mut done = Vec::new();
        for _ in 0..40 {
            // Without something that waits Up looks for an earlier prompt, and Esc clears one.
            let has_line = engine.person.screen().contains("Waiting  ");
            let what = roll(13);
            done.push(what);
            match what {
                0..=2 => {
                    written += 1;
                    let key = [Key::new(Code::Enter), Key::new(Code::Tab), NOW][what as usize];
                    engine.write(&format!("<{written}>"), key);
                }
                3..=4 if has_line => drop(engine.press(Code::Up)),
                5 if has_line => drop(engine.press(Code::Down)),
                6 if has_line => drop(engine.press(shift(Code::Up))),
                7 if has_line => drop(engine.press(shift(Code::Down))),
                8 => drop(engine.press(Code::Enter)),
                9 if engine.works && engine.orders.is_empty() => drop(engine.press(Code::Escape)),
                10 => engine.reads(),
                11 if engine.works => engine.ends("done"),
                _ => drop(engine.step()),
            }
            kept.extend(kept_drafts(&mut engine.person));
        }
        // Everything comes to its end: what is changed goes back, and the turns follow each other.
        engine.settle();
        for _ in 0..written + 3 {
            engine.press(Code::Enter);
            engine.settle();
            engine.reads();
            if engine.works {
                engine.ends("done");
            }
            engine.settle();
        }
        kept.extend(kept_drafts(&mut engine.person));
        let screen = engine.person.screen();
        let everywhere = [engine.read.join("\n"), kept.join("\n")].join("\n");
        for n in 1..=written {
            let count = everywhere.matches(&format!("<{n}>")).count();
            assert_eq!(
                count, 1,
                "seed {seed}, message {n}, keys {done:?}\nread {:#?}\nkept {kept:#?}\n{screen}",
                engine.read
            );
        }
    }
}
