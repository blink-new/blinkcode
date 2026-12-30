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
    Access, Event, EventBody, Message, Part, PermissionMode, Role, SwarmPlan, SwarmStep, SwarmTask, ToolCall,
    ToolResult, swarm::Attempt,
};
use blinkcode_tui::{Abilities, App, Code, Depth, Ground, Input, Key, Options, Screen, Theme};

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
        let begun = Instant::now();
        self.app.input(Input::Key(Key::new(code)));
        self.frame();
        begun.elapsed()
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
    stage.app.set_time(60_000);
    stage.frame();
    println!("allocations for a frame: {same}; bytes when a clock moves: {}", stage.bytes.len());
    assert!(same < 60, "{same} allocations");
    assert!(stage.bytes.len() < 260, "{} bytes", stage.bytes.len());
}

/// 200 parts, 64 agents at work, 32 of them writing at the same time: the list takes a key at
/// once, also on the smallest screen it is made for.
#[test]
#[ignore = "a limit: run with --release"]
fn a_swarm_of_200_parts_takes_a_key_at_once() {
    let mut stage = Stage::new();
    let tasks: Vec<SwarmTask> = (0..200)
        .map(|n| SwarmTask {
            name: format!("part-{n}"),
            goal: format!("Move handler {n} to the new validator."),
            files: vec![format!("src/api/{n}/**")],
            check: Some(format!("cargo test -p api-{n}")),
            ..SwarmTask::default()
        })
        .collect();
    let plan = SwarmPlan { job: "Move them all".into(), tasks, budget_usd: 30.0, ..SwarmPlan::default() };
    let step = |step: SwarmStep| EventBody::Swarm(step);
    stage.send(step(SwarmStep::Planning {
        id: "s1".into(),
        job: "Move them all".into(),
        agent: "a0".into(),
    }));
    stage.send(step(SwarmStep::Proposed { plan: plan.clone() }));
    within("the plan", stage.frame(), 16);
    let (home, base) = ("/copies".into(), "b0".into());
    stage.send(step(SwarmStep::Started { plan, home, base, left_out: Vec::new() }));
    for n in 0..64 {
        let (id, task) = (format!("a{}", n + 1), format!("part-{n}"));
        stage.send(EventBody::AgentStarted {
            id: id.clone(),
            name: task.clone(),
            model: "m".into(),
            task: "t".into(),
        });
        stage.send(step(SwarmStep::TaskStarted {
            task,
            agent: id,
            model: "m".into(),
            attempt: Attempt::First,
        }));
    }
    for (cols, rows) in [(120, 40), (80, 24)] {
        stage.screen.resize(cols, rows);
        for letter in "/agents".chars() {
            stage.key(Code::Char(letter));
        }
        stage.key(Code::Enter);
        let mut keys = Vec::new();
        for round in 0..200 {
            for n in 0..32 {
                stage.seq += 1;
                let body = EventBody::TextDelta { text: format!("word {round} ") };
                stage.app.event(Event {
                    seq: stage.seq,
                    at: stage.seq,
                    agent_id: Some(format!("a{}", n + 1)),
                    body,
                });
            }
            keys.push(stage.key(if round % 40 < 20 { Code::Down } else { Code::Up }));
        }
        within("a key in the list while 32 write", slowest(keys), 16);
        stage.key(Code::Escape);
    }
}

/// The real program in a real terminal.
#[cfg(unix)]
mod live {
    use std::{fs, thread};

    use blinkcode_testkit::{Answers, Key as TerminalKey, Terminal, TerminalOptions};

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
                    terminal.wait_for("Ask for anything").unwrap()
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
        let mut typed = String::from("› ");
        let mut times = Vec::new();
        for letter in "thequickbrownfoxjumpsoverthelazydog".chars() {
            typed.push(letter);
            let begun = Instant::now();
            terminal.type_text(&letter.to_string()).unwrap();
            // Looks every 5 ms, so what is measured is up to that much too long.
            terminal.wait_for(&typed).unwrap();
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
        terminal.wait_for("Unproved").unwrap();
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
        terminal.press(TerminalKey::Ctrl('c')).unwrap();
        terminal.wait_for("ctrl+c again leaves").unwrap();
    }
}
