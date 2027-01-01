//! The limits of `docs/performance.md` that belong to the screen.
//!
//! Times are the slowest of many, not the average: one slow key is the one a person notices.
#![allow(clippy::unwrap_used, reason = "a test that can't make its session should fail")]
#![allow(clippy::print_stdout, reason = "the numbers are the point")]

use std::{
    alloc::{GlobalAlloc, Layout, System},
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant},
};

use blinkcode_protocol::{
    Access, Event, EventBody, Message, Part, PermissionMode, Role, ToolCall, ToolResult,
};
use blinkcode_tui::{
    Abilities, App, Before, Choice, Code, Depth, Ground, Input, Key, Model, Options, Screen, Theme,
};

/// Counts, so that a change that allocates more is seen where a clock would only waver.
struct Counting;

static ALLOCATIONS: AtomicU64 = AtomicU64::new(0);
static HELD: AtomicU64 = AtomicU64::new(0);

// SAFETY: everything is handed on to the system's allocator.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        HELD.fetch_add(layout.size() as u64, Ordering::Relaxed);
        // SAFETY: the caller keeps the contract of `alloc`.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        HELD.fetch_sub(layout.size() as u64, Ordering::Relaxed);
        // SAFETY: the pointer came from `alloc` above, with this layout.
        unsafe { System.dealloc(pointer, layout) }
    }
}

#[global_allocator]
static COUNTING: Counting = Counting;

/// The screen without a terminal: what is measured is our own work for each frame.
struct Stage {
    app: App,
    screen: Screen,
    theme: Theme,
    seq: u64,
    bytes: Vec<u8>,
}

impl Stage {
    fn new() -> Self {
        let mut stage = Self {
            app: App::new(Options::default()),
            screen: Screen::new(120, 40),
            theme: Theme::new(Depth::True, Some(Ground::DARK)),
            seq: 0,
            bytes: Vec::new(),
        };
        stage.send(EventBody::SessionStarted {
            session_id: "s".into(),
            cwd: "/work".into(),
            model: "m".into(),
            permission_mode: PermissionMode::Default,
            effort: None,
            provider: None,
            version: "1".into(),
            forked_from: None,
        });
        stage
    }

    fn send(&mut self, body: EventBody) {
        self.seq += 1;
        self.app.event(Event { seq: self.seq, at: self.seq, agent_id: None, body });
    }

    /// One frame, and how long it took.
    fn frame(&mut self) -> Duration {
        let begun = Instant::now();
        self.app.draw(&mut self.screen);
        self.bytes.clear();
        let abilities = Abilities { whole_frames: true, links: true };
        self.screen.flush(&self.theme, abilities, &mut self.bytes);
        self.app.shown();
        begun.elapsed()
    }

    fn key(&mut self, code: Code) -> Duration {
        self.press(Key::new(code))
    }

    fn press(&mut self, key: Key) -> Duration {
        let begun = Instant::now();
        self.app.input(Input::Key(key));
        self.frame();
        begun.elapsed()
    }

    /// A call begins, and when it is over it has printed something.
    fn call(&mut self, id: &str, name: &str, arguments: &str, meanwhile: impl FnOnce(&mut Self)) {
        let call = ToolCall { id: id.into(), name: name.into(), arguments: arguments.into() };
        self.send(EventBody::ToolStarted { call, access: Access::None, title: String::new() });
        meanwhile(self);
        self.send(EventBody::ToolFinished {
            call_id: id.into(),
            result: ToolResult::ok(id, "It is done."),
            duration_ms: 12,
            display: None,
        });
    }

    /// An agent that is asked for and works until it is done. Gives how long its start took.
    fn agent(&mut self, number: usize) -> Duration {
        let (id, name) = (format!("a{number}"), format!("part {number}"));
        let mut took = Duration::ZERO;
        let arguments = format!(r#"{{"description":"{name}","subagent_type":"explore"}}"#);
        self.call(&format!("t{number}"), "Task", &arguments, |stage| {
            let begun = Instant::now();
            stage.send(EventBody::AgentStarted {
                id: id.clone(),
                name: name.clone(),
                model: format!("maker/model-{}", number % 5),
                task: name.clone(),
                kind: Some("explore".into()),
                folder: None,
            });
            took = begun.elapsed();
            stage.send(EventBody::AgentFinished {
                id,
                ok: true,
                summary: "It is done.".into(),
                cut_off: false,
                stopped: false,
            });
        });
        took
    }

    fn say(&mut self, role: Role, text: String) {
        self.send(EventBody::MessageAdded { message: Message { role, parts: vec![Part::Text { text }] } });
    }

    /// One prompt, one answer with a list and code, and one command with its output.
    fn exchange(&mut self, number: usize, output: &str) {
        self.say(Role::User, format!("Question {number}: why does the parser drop the last token?"));
        self.say(
            Role::Assistant,
            format!(
                "Because of the **boundary** in `split_{number}`:\n\n- it stops one early\n- nobody noticed\n\n\
                 ```rust\nfn split_{number}(text: &str) -> usize {{\n    text.len() - 1 // off by one\n}}\n```\n"
            ),
        );
        let call = ToolCall {
            id: format!("c{number}"),
            name: "Bash".into(),
            arguments: r#"{"command":"cargo test"}"#.into(),
        };
        self.send(EventBody::ToolStarted { call: call.clone(), access: Access::None, title: String::new() });
        self.send(EventBody::ToolFinished {
            call_id: call.id.clone(),
            result: ToolResult::ok(&call.id, output),
            duration_ms: 12,
            display: None,
        });
    }
}

fn slowest(times: impl IntoIterator<Item = Duration>) -> Duration {
    let mut times: Vec<_> = times.into_iter().collect();
    times.sort();
    // One in two hundred may be the machine's fault.
    times[times.len() - 1 - times.len() / 200]
}

fn within(what: &str, time: Duration, limit_ms: u64) {
    println!("{what}: {time:?}, limit {limit_ms} ms");
    assert!(time < Duration::from_millis(limit_ms), "{what}: {time:?}, limit {limit_ms} ms");
}

/// Brief, rule 16: 100,000 events and 1 GB of output open, scroll and take input at once.
#[test]
#[ignore = "a limit: run with --release"]
fn a_session_of_100_000_events_is_as_quick_as_a_new_one() {
    let output = "test result: ok. 1 passed; 0 failed; 0 ignored\n".repeat(850);
    let held = HELD.load(Ordering::Relaxed);
    let mut stage = Stage::new();
    let mut sent = 0;
    for number in 0..25_000 {
        stage.exchange(number, &output);
        sent += output.len();
    }
    assert!(stage.seq > 100_000 && sent > 950_000_000);
    let held = (HELD.load(Ordering::Relaxed) - held) / 1_000_000;
    println!("memory for {} events and {} MB of output: {held} MB", stage.seq, sent / 1_000_000);
    assert!(held < 150, "{held} MB");

    within("first frame", stage.frame(), 5);
    within("a key", slowest((0..400).map(|_| stage.key(Code::Char('x')))), 2);
    let page = |stage: &mut Stage, code| slowest((0..400).map(|_| stage.key(code)));
    within("a page up", page(&mut stage, Code::PageUp), 4);
    within("a page down", page(&mut stage, Code::PageDown), 4);
    let resized = (0..300).map(|step| {
        stage.screen.resize(90 + step % 60, 40);
        stage.frame()
    });
    within("a frame at another width", slowest(resized.collect::<Vec<_>>()), 5);
}

/// 500 agents in a conversation of 20,000 blocks: a start looks only for its own call, and the names of the models
/// come into all rows in one pass.
#[test]
#[ignore = "a limit: run with --release"]
fn a_session_with_500_agents_opens_at_once() {
    let mut stage = Stage::new();
    let (mut starts, begun) = (Vec::new(), Instant::now());
    for agent in 0..500 {
        (0..13).for_each(|number| stage.exchange(agent * 13 + number, "ok"));
        starts.push(stage.agent(agent));
    }
    let opened = begun.elapsed();
    within("a session with 500 agents, opened", opened, 1_500);
    within("the starts of all 500", starts.iter().sum(), 60);
    within("the start of one", slowest(starts), 1);
    stage.frame();
    let model = |number: usize| {
        let model = Model {
            id: format!("maker/model-{number}"),
            name: format!("Model {number}"),
            ..Model::default()
        };
        Choice { value: model.id.clone(), model: Some(model), ..Choice::default() }
    };
    let models: Vec<Choice> = (0..300).rev().map(model).collect();
    let begun = Instant::now();
    stage.app.set_models(models, false);
    stage.frame();
    within("the names of 300 models arrive", begun.elapsed(), 16);
}

/// 50,000 calls: the page of one of them, the list of all, and both while the agent goes on.
#[test]
#[ignore = "a limit: run with --release"]
fn a_list_of_50_000_calls_moves_at_once() {
    let mut stage = Stage::new();
    stage.say(Role::User, "Look at everything.".into());
    for number in 0..50_000 {
        let command = format!(r#"{{"command":"cat part-{number}.txt"}}"#);
        stage.call(&format!("c{number}"), "Bash", &command, |_| ());
    }
    stage.frame();
    within("the page of a call opens", stage.press(Key { ctrl: true, ..Key::new(Code::Char('o')) }), 16);
    within("the call before it", slowest((0..200).map(|_| stage.key(Code::Left))), 16);
    let goes_on = |stage: &mut Stage, number: usize| {
        let begun = Instant::now();
        stage.call(&format!("d{number}"), "Bash", r#"{"command":"make"}"#, |_| ());
        stage.frame();
        begun.elapsed()
    };
    within("a call more behind the page", slowest((0..200).map(|n| goes_on(&mut stage, n))), 16);
    within("the list of all opens", stage.key(Code::Char('l')), 16);
    for code in [Code::Up, Code::Down, Code::PageUp, Code::PageDown, Code::Home, Code::End] {
        within(&format!("{code:?} in the list"), slowest((0..200).map(|_| stage.key(code))), 16);
    }
    within("a call more behind the list", slowest((200..400).map(|n| goes_on(&mut stage, n))), 16);
}

/// 2A10: the head counts after each change, also in a folder with 5,000 changed files of which 5,000 lay there
/// before.
#[test]
#[ignore = "a limit: run with --release"]
fn five_thousand_changed_files_are_counted_at_once() {
    let changed = |line: &str| -> String {
        let file = |n: usize| {
            let name = format!("packages/part{}/src/module_{n}.rs", n % 70);
            format!("diff --git a/{name} b/{name}\n--- a/{name}\n+++ b/{name}\n@@ -1 +1 @@\n-one\n+{line}\n")
        };
        (0..5_000).map(file).collect()
    };
    let (theirs, ours) = (changed("two"), changed("three"));
    let mut before = Before::of(&theirs);
    let mut count = |now: &str| {
        let begun = Instant::now();
        (before.count(now).changed, begun.elapsed())
    };
    let ((none, first), (all, second)) = (count(&theirs), count(&ours));
    assert_eq!((none, all), (0, 5_000));
    within("5,000 files that lay there before", first, 15);
    within("5,000 files that changed since", second, 15);
}

/// TUI-064: an answer of 2 MB, in pieces, and the last frame costs what the first did.
#[test]
#[ignore = "a limit: run with --release"]
fn a_long_answer_streams_at_the_same_speed_to_its_end() {
    for (what, piece) in [
        ("paragraphs", "The parser reads **one** token at a time, and `split` decides. It is short.\n\n"),
        ("one list", "- another item with some `code` in it, and a few more words to wrap\n"),
        ("one code block", "    let value = parse(text)?; // the next line\n"),
        ("one line", "word after word after word "),
    ] {
        let mut stage = Stage::new();
        if what == "one code block" {
            stage.send(EventBody::TextDelta { text: "```rust\n".into() });
        }
        let mut times = Vec::new();
        for _ in 0..2_000 {
            stage.send(EventBody::TextDelta { text: piece.repeat(1_000 / piece.len()) });
            times.push(stage.frame());
        }
        let early = slowest(times[..200].to_vec());
        let late = slowest(times[1_800..].to_vec());
        println!("{what}: early {early:?}, late {late:?}");
        within(what, late, 5);
    }
}

/// The last sentence of a thought stands on the screen while it is thought, and some models think for a megabyte.
#[test]
#[ignore = "a limit: run with --release"]
fn a_long_thought_streams_at_the_same_speed_to_its_end() {
    let mut stage = Stage::new();
    stage.send(EventBody::TurnStarted { turn: 1 });
    let mut times = Vec::new();
    for number in 0..2_000 {
        // Few sentences, so that the last one is long, and letters of several bytes.
        let end = if number % 100 == 0 { "Dann über die Brücke. " } else { "" };
        stage.send(EventBody::ReasoningDelta {
            text: format!("{}{end}", "noch ein Wort für später ".repeat(20)),
        });
        times.push(stage.frame());
    }
    println!("early {:?}, late {:?}", slowest(times[..200].to_vec()), slowest(times[1_800..].to_vec()));
    within("a frame while it thinks", slowest(times[1_800..].to_vec()), 2);
}

/// 4S12: which lines say what went wrong is worked out once, and not with every frame, every key or every size.
#[test]
#[ignore = "a limit: run with --release"]
fn a_command_that_failed_with_48_mb_costs_no_frame() {
    let line = "the server wrote a line of its log, and all of it is well so far\n";
    for (what, end) in
        [("without an error", ""), ("with one at its end", "src/a.rs:3:9: error: no such thing\n")]
    {
        let mut stage = Stage::new();
        stage.send(EventBody::TurnStarted { turn: 1 });
        let call = ToolCall { id: "f".into(), name: "Bash".into(), arguments: "{}".into() };
        stage.send(EventBody::ToolStarted { call, access: Access::None, title: "make".into() });
        let text = line.repeat(47_000_000 / line.len()) + end;
        stage.send(EventBody::ToolFinished {
            call_id: "f".into(),
            result: ToolResult::error("f", text),
            duration_ms: 1,
            // Only what a command printed has data for the screen. Other words of a failure are our own.
            display: Some(serde_json::json!({"notes": 0})),
        });
        let first = stage.frame();
        let error = if end.is_empty() { "well so far" } else { "error: no such thing" };
        assert!(stage.screen.text().contains(error), "{}", stage.screen.text());
        let mut times = Vec::new();
        for number in 0..40 {
            // Something else arrives, so the frame is made anew. The key asks every call whether it has more to show.
            stage.send(EventBody::TextDelta { text: "word ".into() });
            times.push(stage.frame());
            if number % 10 == 0 {
                let began = Instant::now();
                let asks = Key { ctrl: true, ..Key::new(Code::Char('o')) };
                [asks, Code::Escape.into()].into_iter().for_each(|key| stage.app.input(Input::Key(key)));
                times.push(began.elapsed());
            }
        }
        println!("{what}: first {first:?}, later {:?}", slowest(times.clone()));
        within(what, slowest(times), 5);
    }
}

/// TUI-071
#[test]
#[ignore = "a limit: run with --release"]
fn one_line_of_10_mb_is_no_different() {
    let mut stage = Stage::new();
    stage.exchange(1, &"x".repeat(10_000_000));
    let call = ToolCall { id: "f".into(), name: "Bash".into(), arguments: "{}".into() };
    stage.send(EventBody::ToolStarted { call, access: Access::None, title: "cat bundle.js".into() });
    stage.send(EventBody::ToolFinished {
        call_id: "f".into(),
        result: ToolResult::error("f", "y".repeat(10_000_000)),
        duration_ms: 1,
        display: None,
    });
    within("the frame that shows it", stage.frame(), 10);
    within("a key", slowest((0..200).map(|_| stage.key(Code::Char('x')))), 2);
}

/// A letter that stands a million times in one line, looked for on the page of its call. That page has all that was
/// printed.
#[test]
#[ignore = "a limit: run with --release"]
fn a_search_in_one_long_line_is_quick() {
    let mut stage = Stage::new();
    stage.exchange(1, &"x".repeat(1_000_000));
    stage.frame();
    let begun = Instant::now();
    stage.app.input(Input::Key(Key { ctrl: true, ..Key::new(Code::Char('o')) }));
    stage.frame();
    within("the page of the call", begun.elapsed(), 500);
    stage.key(Code::Char('/'));
    // With a list of its own for every place it took 140 ms on the machine that checks this.
    within("a letter that is everywhere", stage.key(Code::Char('x')), 120);
}

/// TUI-091: what a frame costs when only a clock moves, and when nothing does.
#[test]
#[ignore = "a limit: run with --release"]
fn a_frame_allocates_and_writes_little() {
    let mut stage = Stage::new();
    for number in 0..200 {
        stage.exchange(number, "ok");
    }
    stage.send(EventBody::TurnStarted { turn: 1 });
    stage.frame();
    stage.frame();
    assert!(stage.bytes.is_empty(), "nothing changed, so nothing is written");

    let before = ALLOCATIONS.load(Ordering::Relaxed);
    stage.frame();
    let same = ALLOCATIONS.load(Ordering::Relaxed) - before;
    // Now it says that nothing was heard for a while, and from then on only a number changes.
    stage.app.set_time(60_000);
    stage.frame();
    stage.app.set_time(61_000);
    stage.frame();
    println!("allocations for a frame: {same}; bytes when a clock moves: {}", stage.bytes.len());
    assert!(same < 60, "{same} allocations");
    assert!(stage.bytes.len() < 200, "{} bytes", stage.bytes.len());
}

/// The real program in a real terminal.
#[cfg(unix)]
mod live {
    use std::{fs, thread};

    use blinkcode_testkit::{Answers, Terminal, TerminalOptions, look::is_idle};

    use super::*;

    const SESSIONS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/sessions");

    fn start(session: &str, answers: Answers) -> Terminal {
        let options = TerminalOptions {
            program: env!("CARGO_BIN_EXE_blinkcode-play").into(),
            args: vec![session.into(), "--speed".into(), "0".into()],
            cwd: std::env::temp_dir(),
            env: Vec::new(),
            rows: 40,
            cols: 120,
        };
        Terminal::start_with(options, answers).unwrap()
    }

    fn modern() -> Answers {
        Answers::modern("rgb:d9/dc/e3", "rgb:0e/10/15")
    }

    /// Also in a terminal that answers nothing, where the program waits for the colors.
    #[test]
    #[ignore = "a limit: run with --release"]
    fn the_first_frame_is_there_at_once() {
        for (what, answers) in [("with answers", modern()), ("without", Answers::none())] {
            let mut times: Vec<_> = (0..21)
                .map(|_| {
                    let terminal = start(&format!("{SESSIONS}/first-start.jsonl"), answers.clone());
                    terminal.wait_until("an empty prompt", is_idle).unwrap();
                    terminal.elapsed()
                })
                .collect();
            times.sort();
            within(&format!("start to first frame, {what}"), times[10], 50);
        }
    }

    /// TUI-064, TUI-224: letters typed while 1,000 tokens a second arrive.
    #[test]
    #[ignore = "a limit: run with --release"]
    fn a_key_is_on_the_screen_at_once_while_text_streams() {
        let folder = tempfile::tempdir().unwrap();
        let session = folder.path().join("stream.jsonl");
        let mut lines = vec![r#"{"seq":1,"at":0,"type":"turn_started","turn":1}"#.to_owned()];
        lines.extend(
            (0..20_000)
                .map(|n| format!(r#"{{"seq":{},"at":{},"type":"text_delta","text":"word{n} "}}"#, n + 2, n)),
        );
        fs::write(&session, lines.join("\n")).unwrap();
        let options = TerminalOptions {
            program: env!("CARGO_BIN_EXE_blinkcode-play").into(),
            args: vec![session.display().to_string()],
            cwd: std::env::temp_dir(),
            env: Vec::new(),
            rows: 40,
            cols: 120,
        };
        let terminal = Terminal::start_with(options, modern()).unwrap();
        terminal.wait_for("word500").unwrap();
        // Over a slow line this is what a person waits for. Rows that only move up are moved by
        // the terminal.
        let (before, begun) = (terminal.raw_output().len(), Instant::now());
        thread::sleep(Duration::from_secs(2));
        let written = (terminal.raw_output().len() - before) as f64 / begun.elapsed().as_secs_f64() / 1024.0;
        println!("written while text streams: {written:.0} KB a second, limit 40");
        assert!(written < 40.0, "{written} KB a second");
        let mut typed = String::new();
        let mut times = Vec::new();
        for letter in "thequickbrownfoxjumpsoverthelazydog".chars() {
            typed.push(letter);
            let begun = Instant::now();
            terminal.type_text(&letter.to_string()).unwrap();
            // Looks every 5 ms, so what is measured is up to that much too long.
            terminal.wait_for_marked(&typed).unwrap();
            times.push(begun.elapsed());
            thread::sleep(Duration::from_millis(20));
        }
        times.sort();
        within("a key while text streams, in the middle", times[times.len() / 2], 25);
        within("a key while text streams, at most", times[times.len() - 1], 60);
    }

    /// TUI-079: nothing is written and nearly nothing is computed when nothing happens.
    #[test]
    #[cfg(target_os = "linux")]
    #[ignore = "a limit: run with --release"]
    fn an_idle_screen_does_nothing() {
        let terminal = start(&format!("{SESSIONS}/receipt.jsonl"), modern());
        terminal.wait_for("Unchecked").unwrap();
        thread::sleep(Duration::from_millis(500));
        let id = terminal.process_id().unwrap();
        let ticks = || {
            let stat = fs::read_to_string(format!("/proc/{id}/stat")).unwrap();
            let fields: Vec<_> = stat.rsplit(')').next().unwrap().split_whitespace().collect();
            fields[11].parse::<u64>().unwrap() + fields[12].parse::<u64>().unwrap()
        };
        let (before, written) = (ticks(), terminal.raw_output().len());
        thread::sleep(Duration::from_secs(10));
        // One tick is 10 ms: 0.1% of the ten seconds.
        println!("ticks in 10 s: {}", ticks() - before);
        assert!(ticks() - before <= 1);
        assert_eq!(terminal.raw_output().len(), written, "an idle screen writes nothing");

        let status = fs::read_to_string(format!("/proc/{id}/status")).unwrap();
        let line = status.lines().find(|line| line.starts_with("VmRSS")).unwrap();
        let held = line.split_whitespace().nth(1).unwrap().parse::<u64>().unwrap() / 1_000;
        println!("memory, idle: {held} MB, limit 40 MB");
        assert!(held < 40, "{line}");
        terminal.press(blinkcode_testkit::Key::Ctrl('c')).unwrap();
        terminal.wait_for("ctrl+c again leaves").unwrap();
    }
}
