//! The three screens that set the look, as text.

#![allow(clippy::unwrap_used, reason = "a test that can't read its session should fail")]

use std::fs;

use blinkcode_protocol::Event;
use blinkcode_tui::{App, Screen};

fn screen(session: &str, cols: usize, rows: usize) -> String {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/sessions");
    let options = fs::read_to_string(format!("{folder}/options.json")).unwrap();
    let mut app = App::new(serde_json::from_str(&options).unwrap());
    for line in fs::read_to_string(format!("{folder}/{session}.jsonl")).unwrap().lines() {
        app.event(serde_json::from_str::<Event>(line).unwrap());
    }
    let mut screen = Screen::new(cols, rows);
    app.settle_for_picture(&mut screen);
    screen.text()
}

#[test]
fn first_start() {
    insta::assert_snapshot!(screen("first-start", 110, 30));
}

#[test]
fn working_turn_with_a_diff() {
    insta::assert_snapshot!(screen("working-turn", 110, 44));
}

#[test]
fn permission_question() {
    insta::assert_snapshot!(screen("permission", 110, 44));
}

/// F-0558
#[test]
fn plan_that_waits() {
    insta::assert_snapshot!(screen("plan", 100, 40));
}

/// In a small window its end is out of sight, and so is the yes.
#[test]
fn plan_in_a_small_window() {
    insta::assert_snapshot!(screen("plan", 60, 24));
}

#[test]
fn takeover_offer() {
    insta::assert_snapshot!(screen("takeover", 80, 24));
}

#[test]
fn undo_plan() {
    insta::assert_snapshot!(screen("undo", 80, 32));
}

#[test]
fn receipt_of_a_turn() {
    insta::assert_snapshot!(screen("receipt", 80, 34));
}

/// What the project would run is shown with the lines that changed, and Enter leaves it off.
#[test]
fn trust_shows_what_would_run() {
    use blinkcode_tui::{Code, Effect, Input, Key};
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/sessions");
    let open = || {
        let mut app = App::new(blinkcode_tui::Options::default());
        let held = fs::read_to_string(format!("{folder}/held.json")).unwrap();
        app.set_time(10_000);
        app.hold(serde_json::from_str(&held).unwrap());
        for code in "/trust".chars().map(Code::Char).chain([Code::Enter]) {
            app.input(Input::Key(Key::new(code)));
        }
        let mut screen = Screen::new(80, 30);
        app.settle_for_picture(&mut screen);
        (app, screen.text())
    };
    let (mut app, shown) = open();
    insta::assert_snapshot!(shown);
    app.input(Input::Key(Key::new(Code::Enter)));
    assert!(!app.take_effects().iter().any(|effect| matches!(effect, Effect::Trust(_))));
    let (mut app, _) = open();
    app.input(Input::Key(Key::new(Code::Char('y'))));
    assert!(app.take_effects().contains(&Effect::Trust(vec![0, 1])));

    // Too early it is no answer, and it doesn't stop a later one either.
    let (mut app, _) = open();
    let key = |code| Input::Key(Key::new(code));
    app.input(key(Code::Char('n')));
    let text = |app: &mut App| {
        let mut screen = Screen::new(80, 30);
        app.settle_for_picture(&mut screen);
        screen.text()
    };
    let shown = text(&mut app);
    assert!(shown.contains("› n") && shown.contains("/trust asks again"), "{shown}");
    let (mut app, _) = open();
    app.input(key(Code::Up));
    app.set_time(10_100);
    app.input(key(Code::Char('3')));
    let mut screen = Screen::new(80, 30);
    app.draw(&mut screen);
    app.shown();
    app.input(key(Code::Char('y')));
    assert!(!app.take_effects().iter().any(|effect| matches!(effect, Effect::Trust(_))));
    app.set_time(20_000);
    app.input(key(Code::Char('y')));
    assert!(text(&mut app).contains("Trust this? 2 of 2"));
}

/// What the program has to say about the start stands under the first screen, not in its place.
#[test]
fn a_notice_leaves_the_first_screen_there() {
    let mut app = App::new(blinkcode_tui::Options { folder: "~/code".into(), ..Default::default() });
    let notice = r#"{"seq":1,"at":1,"type":"notice","text":"settings.json:3: `colour` isn't a setting"}"#;
    app.event(serde_json::from_str::<Event>(notice).unwrap());
    let mut screen = Screen::new(80, 24);
    app.settle_for_picture(&mut screen);
    insta::assert_snapshot!(screen.text());
}

/// The receipt says `u undo`: the key does it, and a word that begins with u is only a word.
#[test]
fn u_after_a_turn_undoes_and_words_stay_whole() {
    use blinkcode_protocol::Command;
    use blinkcode_tui::{Code, Input, Key};
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/sessions");
    let play = |app: &mut App, session: &str, is_wanted: &dyn Fn(&str) -> bool| {
        for line in fs::read_to_string(format!("{folder}/{session}.jsonl")).unwrap().lines() {
            if is_wanted(line) {
                app.event(serde_json::from_str::<Event>(line).unwrap());
            }
        }
    };
    let start = || {
        let mut app = App::new(blinkcode_tui::Options::default());
        play(&mut app, "receipt", &|_| true);
        app.take_commands();
        app
    };
    let press = |app: &mut App, letter: char| app.input(Input::Key(Key::new(Code::Char(letter))));
    let shown = |app: &mut App| {
        let mut screen = Screen::new(80, 40);
        app.settle_for_picture(&mut screen);
        screen.text()
    };
    let plan = |app: &mut App| play(app, "undo", &|line| line.contains("rewind_planned"));

    let mut app = start();
    press(&mut app, 'u');
    assert_eq!(app.take_commands(), [Command::PlanRewind { to_event: None }]);
    plan(&mut app);
    assert!(shown(&mut app).contains("Undo files and conversation"));

    // The plan comes in the middle of a word, or before its second letter.
    for letters_before in [1, 3] {
        let mut app = start();
        for (at, letter) in "update".chars().enumerate() {
            if at == letters_before {
                plan(&mut app);
            }
            press(&mut app, letter);
        }
        let shown = shown(&mut app);
        assert!(shown.contains("› update") && !shown.contains("Undo files"), "{shown}");
    }
}

/// Half an amount is a wrong amount, so the model's name gives way to it.
#[test]
fn the_money_is_whole_in_every_window() {
    for cols in 24..=120 {
        let shown = screen("receipt", cols, 34);
        let last = shown.lines().rev().find(|row| row.contains('$')).unwrap_or_default().trim_end();
        let is_whole = ["$0.006", "$0.006 of $2.00"].iter().any(|amount| last.ends_with(amount));
        assert!(is_whole, "{cols} columns: {last}");
    }
}

/// TUI-105
#[test]
fn everything_fits_a_small_terminal() {
    let sessions = [
        "first-start",
        "working-turn",
        "permission",
        "plan",
        "takeover",
        "undo",
        "receipt",
        "swarm-plan",
        "swarm",
    ];
    for session in sessions {
        for (cols, rows) in [(80, 24), (60, 16), (40, 12), (20, 10), (5, 3), (1, 1), (200, 1), (1, 200)] {
            let text = screen(session, cols, rows);
            assert!(text.lines().count() <= rows, "{session} at {cols}x{rows}\n{text}");
        }
    }
    insta::assert_snapshot!(screen("permission", 40, 20));
}

mod several_agents {
    use blinkcode_protocol::{Command, Event};
    use blinkcode_tui::{App, Code, Input, Key, Options, Screen};

    fn app() -> App {
        let mut app = App::new(Options::default());
        let mut seq = 0;
        let mut send = |app: &mut App, agent: Option<&str>, body: &str| {
            seq += 1;
            let agent = agent.map(|id| format!(r#""agent_id":"{id}","#)).unwrap_or_default();
            let line = format!(r#"{{"seq":{seq},"at":{},{agent}{body}}}"#, seq * 1_000);
            app.event(serde_json::from_str::<Event>(&line).unwrap());
        };
        let say = |role: &str, text: &str| {
            format!(
                r#""type":"message_added","message":{{"role":"{role}","parts":[{{"type":"text","text":"{text}"}}]}}"#
            )
        };
        send(&mut app, None, r#""type":"turn_started","turn":1"#);
        send(&mut app, None, &say("user", "move the handlers"));
        for (id, name) in [("a1", "orders"), ("a2", "invoices"), ("a3", "users")] {
            send(
                &mut app,
                None,
                &format!(
                    r#""type":"agent_started","id":"{id}","name":"{name}","model":"m","task":"move {name}""#
                ),
            );
            send(&mut app, Some(id), &say("assistant", &format!("I read {name}.rs")));
        }
        send(&mut app, None, r#""type":"agent_finished","id":"a3","ok":true,"summary":"Moved it""#);
        send(&mut app, None, &say("assistant", "three agents are at work"));
        app
    }

    fn draw(app: &mut App) -> String {
        let mut screen = Screen::new(90, 24);
        app.draw(&mut screen);
        app.shown();
        screen.text()
    }

    fn press(app: &mut App, code: Code, ctrl: bool) -> String {
        app.input(Input::Key(Key { ctrl, ..Key::new(code) }));
        draw(app)
    }

    /// TUI-331, TUI-332, TUI-097
    #[test]
    fn an_agent_is_opened_told_something_and_left_again() {
        let mut app = app();
        assert!(!draw(&mut app).contains("orders.rs"), "agents don't talk into the main conversation");
        press(&mut app, Code::Char('d'), false);
        insta::assert_snapshot!(press(&mut app, Code::Char('t'), true));
        press(&mut app, Code::Down, false);
        let inside = press(&mut app, Code::Enter, false);
        assert!(
            inside.contains("I read invoices.rs") && inside.contains("Tell invoices something"),
            "{inside}"
        );
        for letter in "stop there".chars() {
            press(&mut app, Code::Char(letter), false);
        }
        press(&mut app, Code::Enter, false);
        let told = Command::AgentMessage { agent_id: "a2".into(), text: "stop there".into() };
        assert_eq!(app.take_commands(), [told]);
        let back = press(&mut app, Code::Escape, false);
        assert!(
            back.contains("three agents are at work") && back.contains("› d"),
            "the draft waited: {back}"
        );
        assert_eq!(app.take_commands(), []);
    }

    #[test]
    fn the_list_says_who_asks_while_the_question_waits() {
        let mut app = app();
        let ask = r#"{"seq":50,"at":50000,"agent_id":"a2","type":"permission_requested","request_id":"p","call":{"id":"c","name":"Bash","arguments":"{}"},"access":{"kind":"execute","command":"npm install zod","cwd":"/w"},"reason":"no rule"}"#;
        app.event(serde_json::from_str::<Event>(ask).unwrap());
        let shown = press(&mut app, Code::Char('t'), true);
        assert!(shown.contains("invoices: Run this command?"), "{shown}");
        assert!(shown.contains("Needs you") && shown.contains("! invoices"), "{shown}");
    }

    #[test]
    fn stopping_an_agent_takes_two_keys() {
        let mut app = app();
        press(&mut app, Code::Char('t'), true);
        assert!(press(&mut app, Code::Char('x'), true).contains("ctrl+x again stops orders"));
        assert_eq!(app.take_commands(), []);
        press(&mut app, Code::Char('x'), true);
        assert_eq!(app.take_commands(), [Command::AgentStop { agent_id: "a1".into() }]);
    }

    /// TUI-315
    #[test]
    fn leaving_says_what_would_stop() {
        let mut app = app();
        for letter in "/exit".chars() {
            press(&mut app, Code::Char(letter), false);
        }
        let said = press(&mut app, Code::Enter, false);
        assert!(said.contains("stops the work, also of 2 agents, and leaves"), "{said}");
        assert!(app.take_commands().is_empty());
        app.set_time(9_500);
        press(&mut app, Code::Char('c'), true);
        assert_eq!(app.take_commands(), [Command::Interrupt]);
        press(&mut app, Code::Char('c'), true);
        assert_eq!(app.take_commands(), [Command::Shutdown]);
    }

    /// TUI-274: stopped before the model read it, so the words are the person's again.
    #[test]
    fn a_message_nobody_read_comes_back() {
        let mut app = app();
        let back = r#"{"seq":60,"at":60000,"type":"prompts_returned","prompts":[[{"type":"text","text":"one long message"}]]}"#;
        app.event(serde_json::from_str::<Event>(back).unwrap());
        assert!(draw(&mut app).contains("› one long message"));
    }

    /// TUI-265, TUI-114: nobody answers for two hours, scrolled up, and it still waits.
    #[test]
    fn a_question_waits_for_ever_and_in_sight() {
        let mut app = app();
        let ask = r#"{"seq":50,"at":50000,"type":"permission_requested","request_id":"p","call":{"id":"c","name":"Bash","arguments":"{}"},"access":{"kind":"execute","command":"make","cwd":"/w"},"reason":"no rule"}"#;
        app.event(serde_json::from_str::<Event>(ask).unwrap());
        press(&mut app, Code::PageUp, false);
        app.set_time(50_000 + 7_200_000);
        assert!(draw(&mut app).contains("Run this command?"));
        assert_eq!(app.take_commands(), []);
    }

    /// TUI-328, TUI-277: letters filter, and no plain key alone does anything lasting.
    #[test]
    fn letters_never_act_in_a_list_or_an_empty_prompt() {
        let mut app = app();
        press(&mut app, Code::Char('t'), true);
        for letter in "dq1/jx".chars() {
            press(&mut app, Code::Char(letter), false);
        }
        assert!(draw(&mut app).contains("› dq1/jx"));
        press(&mut app, Code::Escape, false);
        press(&mut app, Code::Escape, false);
        for code in [Code::Left, Code::Left, Code::Right, Code::Up, Code::Down, Code::Delete, Code::Backspace]
        {
            press(&mut app, code, false);
        }
        assert_eq!(app.take_commands(), []);
        assert!(app.take_effects().is_empty());
    }

    /// TUI-266, TUI-267, TUI-268
    #[test]
    fn a_prompt_for_later_waits_and_can_be_taken_back() {
        let mut app = app();
        let queue = |app: &mut App, text: &str| {
            for letter in text.chars() {
                press(app, Code::Char(letter), false);
            }
            press(app, Code::Tab, false)
        };
        queue(&mut app, "first");
        let both = queue(&mut app, "second");
        assert!(both.contains("Next     first") && both.contains("Then     second"), "{both}");
        assert!(press(&mut app, Code::Up, false).contains("› second"));
        press(&mut app, Code::Char('c'), true);
        assert_eq!(app.take_commands(), [Command::Interrupt]);
        let end = |outcome: &str| {
            let line = format!(
                r#"{{"seq":90,"at":90000,"type":"turn_finished","turn":1,"outcome":"{outcome}","duration_ms":5}}"#
            );
            serde_json::from_str::<Event>(&line).unwrap()
        };
        app.event(end("interrupted"));
        assert_eq!(app.take_commands(), [], "after a stop nothing goes out by itself");
        app.event(end("done"));
        assert!(
            matches!(&app.take_commands()[..], [Command::Prompt { parts }] if format!("{parts:?}").contains("first"))
        );
    }
}

mod moments {
    use blinkcode_protocol::Event;
    use blinkcode_tui::{App, Options, Screen};

    fn frames(events: &[&str], options: Options) -> (App, Vec<String>) {
        let mut app = App::new(options);
        for line in events {
            app.event(serde_json::from_str::<Event>(line).unwrap());
        }
        let mut frames = Vec::new();
        // Exactly the frames that the app asks for.
        for _ in 0..100 {
            let mut screen = Screen::new(60, 12);
            app.draw(&mut screen);
            app.shown();
            frames.push(screen.text());
            let Some(at) = app.wakes_at() else { break };
            app.set_time(at);
        }
        (app, frames)
    }

    const REWOUND: &str =
        r#"{"seq":9,"at":5000,"type":"rewound","to_event":2,"files":["a","b"],"conversation":true}"#;
    const PROMPT: &str = r#"{"seq":2,"at":1000,"type":"message_added","message":{"role":"user","parts":[{"type":"text","text":"clean up"}]}}"#;
    const EARLIER: &str = r#"{"seq":1,"at":500,"type":"message_added","message":{"role":"user","parts":[{"type":"text","text":"hello"}]}}"#;

    #[test]
    fn an_undo_counts_the_files_and_gives_the_prompt_back() {
        let files: Vec<String> = (0..41_208).map(|n| format!("\"f{n}\"")).collect();
        let many = REWOUND.replace("\"a\",\"b\"", &files.join(","));
        let (_, frames) = frames(&[EARLIER, PROMPT, &many], Options::default());
        assert!(frames.len() > 20, "it counts up: {} frames", frames.len());
        let last = frames.last().unwrap();
        assert!(last.contains("41,208 files are back") && last.contains("/redo"), "{last}");
        assert!(last.contains("hello") && last.contains("› clean up"), "{last}");
        assert!(!frames[2].contains("41,208"), "{}", frames[2]);
    }

    /// The step back is itself a step that can be taken back, as often as somebody likes.
    #[test]
    fn a_redo_shows_what_was_undone_and_can_be_undone() {
        let step = |seq: u64, to: u64| {
            format!(
                r#"{{"seq":{seq},"at":{seq}000,"type":"rewound","to_event":{to},"files":["a"],"conversation":true}}"#
            )
        };
        let rewound: serde_json::Value = serde_json::from_str(REWOUND).unwrap();
        let (undo, back) = (rewound["seq"].as_u64().unwrap(), rewound["to_event"].as_u64().unwrap());
        let steps =
            [step(undo, back), step(undo + 1, undo), step(undo + 2, undo + 1), step(undo + 3, undo + 2)];
        for count in 1..=steps.len() {
            let mut events = vec![EARLIER, PROMPT];
            events.extend(steps[..count].iter().map(String::as_str));
            let still = Options { still: true, ..Options::default() };
            let (_, frames) = frames(&events, still);
            let last = frames.last().unwrap();
            let above: String = last.lines().take_while(|row| !row.contains('─')).collect();
            assert_eq!(above.contains("clean up"), count % 2 == 0, "after {count} steps:\n{last}");
            assert_eq!(last.matches("1 file is back").count(), 1, "{last}");
        }
    }

    /// TUI-175, TUI-079: no motion when it isn't wanted, and none that goes on.
    #[test]
    fn motion_ends_and_can_be_switched_off() {
        let still = Options { still: true, ..Options::default() };
        assert_eq!(frames(&[EARLIER, PROMPT, REWOUND], still).1.len(), 1);
        let (app, frames) = frames(&[EARLIER, PROMPT, REWOUND], Options::default());
        assert!(frames.len() < 60 && app.wakes_at().is_none());
    }

    #[test]
    fn a_light_runs_along_the_line_of_a_proved_turn() {
        let proved = r#"{"seq":3,"at":2000,"type":"turn_receipt","turn":1,"receipt":{"checks":[{"command":"make test","exit_code":0}],"unproved":[],"files":{"changed":1,"created":0,"deleted":0,"lines_added":1,"lines_removed":0},"usage":{"input":10,"cache_read":0,"cache_write":0,"output":1,"reasoning":0}}}"#;
        let finished =
            r#"{"seq":4,"at":2000,"type":"turn_finished","turn":1,"outcome":"done","duration_ms":900}"#;
        let (_, moving) = frames(&[PROMPT, proved, finished], Options::default());
        assert!(moving.len() > 20 && moving.iter().any(|frame| frame.contains('━')));
        assert!(!moving.last().unwrap().contains('━'));
        let open = proved.replace("\"unproved\":[]", "\"unproved\":[\"Windows\"]");
        assert_eq!(frames(&[PROMPT, &open, finished], Options::default()).1.len(), 1, "nothing to celebrate");
    }
}

mod answering {
    use blinkcode_protocol::{Command, Decision, Event, EventBody};
    use blinkcode_tui::{App, Code, Input, Key, Options, Screen};

    /// An app with a permission question that arrived at `at`, drawn once.
    fn asked(app: &mut App, id: &str, at: u64) {
        let line = r#"{"seq":1,"at":0,"type":"permission_requested","request_id":"","call":{"id":"c","name":"Bash","arguments":"{}"},"access":{"kind":"execute","command":"make","cwd":"/w"},"reason":"no rule","suggested_rule":"Bash(make:*)"}"#;
        let mut event: Event = serde_json::from_str(line).unwrap();
        event.at = at;
        if let EventBody::PermissionRequested { request_id, .. } = &mut event.body {
            *request_id = id.into();
        }
        app.event(event);
        draw(app);
    }

    fn draw(app: &mut App) -> String {
        let mut screen = Screen::new(80, 24);
        app.draw(&mut screen);
        app.shown();
        screen.text()
    }

    fn press(app: &mut App, code: Code, at: u64) {
        app.set_time(at);
        app.input(Input::Key(code.into()));
        draw(app);
    }

    fn answer(id: &str) -> Vec<Command> {
        vec![Command::Permission { request_id: id.into(), decision: Decision::Allow }]
    }

    /// TUI-259: `yes please do 1 and 2`, ten keys a second, then Enter.
    #[test]
    fn typing_goes_to_the_draft_and_answers_nothing() {
        let mut app = App::new(Options::default());
        asked(&mut app, "a", 1_000);
        let text = "yes please do 1 and 2";
        for (index, letter) in text.chars().enumerate() {
            press(&mut app, Code::Char(letter), 1_010 + index as u64 * 100);
        }
        press(&mut app, Code::Enter, 1_010 + text.len() as u64 * 100);
        assert_eq!(app.take_commands(), []);
        assert!(draw(&mut app).contains(&format!("Draft    {text}")));
        press(&mut app, Code::Enter, 9_000);
        assert_eq!(app.take_commands(), answer("a"));
    }

    /// TUI-260, TUI-261
    #[test]
    fn a_double_enter_answers_only_the_question_that_was_read() {
        let mut app = App::new(Options::default());
        asked(&mut app, "a", 1_000);
        asked(&mut app, "b", 1_950);
        asked(&mut app, "c", 1_960);
        press(&mut app, Code::Enter, 2_000);
        press(&mut app, Code::Enter, 2_030);
        let held = Key { repeat: true, ..Key::new(Code::Enter) };
        for at in 0..40 {
            app.set_time(2_100 + at * 30);
            app.input(Input::Key(held));
            draw(&mut app);
        }
        assert_eq!(app.take_commands(), answer("a"));
        assert!(draw(&mut app).contains("1 more waiting"));
    }

    /// TUI-177, TUI-191, TUI-151
    #[test]
    fn bursts_pastes_and_focus_do_not_answer() {
        let mut app = App::new(Options::default());
        asked(&mut app, "a", 1_000);
        app.set_time(5_000);
        for code in [Code::Char('y'), Code::Char('1'), Code::Enter] {
            app.input(Input::Key(Key { burst: true, ..Key::new(code) }));
        }
        app.set_time(9_000);
        app.input(Input::Paste("y\n1\n".into()));
        app.input(Input::Focus(true));
        press(&mut app, Code::Enter, 9_200);
        assert_eq!(app.take_commands(), []);
        assert!(draw(&mut app).contains("Draft    y1y 1"));
    }
}

fn play(session: &str) -> App {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/sessions");
    let mut app = App::new(blinkcode_tui::Options { folder: "~/code/orders".into(), ..Default::default() });
    for line in fs::read_to_string(format!("{folder}/{session}.jsonl")).unwrap().lines() {
        app.event(serde_json::from_str::<Event>(line).unwrap());
    }
    app
}

fn picture(app: &mut App, cols: usize, rows: usize) -> String {
    let mut screen = Screen::new(cols, rows);
    app.settle_for_picture(&mut screen);
    screen.text()
}

mod swarm {
    use super::*;
    use blinkcode_protocol::{Command, SwarmOrder};
    use blinkcode_tui::{Code, Effect, Input, Key};

    fn press(app: &mut App, code: Code) {
        app.input(Input::Key(Key::new(code)));
    }

    fn write(app: &mut App, words: &str) {
        words.chars().for_each(|letter| press(app, Code::Char(letter)));
        press(app, Code::Enter);
    }

    fn orders(app: &mut App) -> Vec<SwarmOrder> {
        let orders = app.take_commands().into_iter();
        orders
            .filter_map(|command| if let Command::Swarm(order) = command { Some(order) } else { None })
            .collect()
    }

    /// The plan with its files, checks, models, likely cost and limit, before anything starts.
    #[test]
    fn a_plan_asks_before_it_starts() {
        let mut app = play("swarm-plan");
        insta::assert_snapshot!(picture(&mut app, 100, 48));
        // Drawn just now, no key counts as an answer.
        let mut early = play("swarm-plan");
        early.draw(&mut Screen::new(100, 48));
        early.shown();
        press(&mut early, Code::Enter);
        assert!(orders(&mut early).is_empty());

        press(&mut app, Code::Enter);
        assert!(matches!(&orders(&mut app)[..], [SwarmOrder::Start { plan }] if plan.tasks.len() == 7));
        let mut app = play("swarm-plan");
        picture(&mut app, 100, 48);
        press(&mut app, Code::Escape);
        assert_eq!(orders(&mut app), [SwarmOrder::Dismiss]);
    }

    /// Changed as text in the prompt, the plan starts as the person left it.
    #[test]
    fn a_plan_can_be_changed_before_it_starts() {
        let mut app = play("swarm-plan");
        picture(&mut app, 100, 48);
        press(&mut app, Code::Char('e'));
        assert!(orders(&mut app).is_empty());
        let shown = picture(&mut app, 100, 60);
        assert!(shown.contains("/swarm start") || shown.contains("== docs"), "{shown}");
        press(&mut app, Code::Enter);
        assert!(matches!(&orders(&mut app)[..], [SwarmOrder::Start { plan }] if plan.budget_usd == 3.0));
    }

    /// Who needs the person stands first, a part that nobody works on yet has a row too, and two
    /// lines on top say how far all of it is.
    #[test]
    fn the_list_shows_the_whole_swarm() {
        let mut app = play("swarm");
        assert!(picture(&mut app, 100, 30).contains("npm install zod"), "the question comes first");
        press(&mut app, Code::Char('3'));
        app.take_commands();
        let mut app = play("swarm");
        // The question is answered by somebody else.
        let answered = r#"{"seq":99,"at":1798000123000,"agent_id":"a6","type":"permission_resolved","request_id":"1","allowed":true,"by":"person"}"#;
        app.event(serde_json::from_str::<Event>(answered).unwrap());
        write(&mut app, "/swarm");
        let shown = picture(&mut app, 100, 30);
        insta::assert_snapshot!(shown);
        insta::assert_snapshot!("the_same_on_a_small_terminal", picture(&mut app, 40, 16));
        // The first of the list is at work: stopped after the second press only.
        let stop = || Input::Key(Key { ctrl: true, ..Key::new(Code::Char('x')) });
        app.input(stop());
        assert!(orders(&mut app).is_empty());
        app.input(stop());
        assert!(matches!(&orders(&mut app)[..], [SwarmOrder::Stop { task: Some(_) }]));
        "docs".chars().for_each(|letter| press(&mut app, Code::Char(letter)));
        press(&mut app, Code::Enter);
        assert!(picture(&mut app, 100, 30).contains("Nobody works on docs yet"));
    }

    /// F-0235's words in the screen: they go to one part, and to nobody when there is none.
    #[test]
    fn words_go_to_the_part_they_name() {
        let mut app = play("swarm");
        let answered = r#"{"seq":99,"at":1798000123000,"agent_id":"a6","type":"permission_resolved","request_id":"1","allowed":true,"by":"person"}"#;
        app.event(serde_json::from_str::<Event>(answered).unwrap());
        write(&mut app, "@orders stop using mocks");
        let tell = SwarmOrder::Tell { task: "orders".into(), text: "stop using mocks".into() };
        assert_eq!(orders(&mut app), [tell]);
        write(&mut app, "@nobody hello");
        assert!(matches!(&app.take_commands()[..], [Command::Prompt { .. }]));
        // Tab keeps a prompt until this turn is done. Words for a part don't wait for that.
        let started = r#"{"seq":101,"at":1798000124000,"type":"turn_started","turn":9}"#;
        app.event(serde_json::from_str::<Event>(started).unwrap());
        "@orders use tabs".chars().for_each(|letter| press(&mut app, Code::Char(letter)));
        press(&mut app, Code::Tab);
        let tell = SwarmOrder::Tell { task: "orders".into(), text: "use tabs".into() };
        assert_eq!(orders(&mut app), [tell]);
    }

    /// Behind `@` the parts come before the files, and only where a name means one of them.
    #[test]
    fn the_parts_are_offered_where_a_prompt_begins() {
        let offered = |typed: &str| {
            let mut app = play("swarm");
            let answered = r#"{"seq":99,"at":1798000123000,"agent_id":"a6","type":"permission_resolved","request_id":"1","allowed":true,"by":"person"}"#;
            app.event(serde_json::from_str::<Event>(answered).unwrap());
            app.take_effects();
            typed.chars().for_each(|letter| press(&mut app, Code::Char(letter)));
            let asked = app.take_effects().into_iter().rev().find_map(|effect| match effect {
                Effect::FindFiles { asked, .. } => Some(asked),
                _ => None,
            });
            app.found(asked.unwrap(), vec!["src/orders.rs".into()], true);
            app
        };
        let mut app = offered("@ord");
        let shown = picture(&mut app, 100, 30);
        let (part, file) = (shown.find("part of the swarm: "), shown.find("src/orders.rs"));
        assert!(part.is_some() && part < file, "{shown}");
        press(&mut app, Code::Enter);
        write(&mut app, "hurry");
        let tell = SwarmOrder::Tell { task: "orders".into(), text: "hurry".into() };
        assert_eq!(orders(&mut app), [tell]);
        let shown = picture(&mut offered("look at @ord"), 100, 30);
        assert!(shown.contains("src/orders.rs") && !shown.contains("part of the swarm"), "{shown}");
        assert!(picture(&mut offered("@"), 100, 30).contains("everybody who works on the swarm"));
    }

    /// Nothing is thrown away by the key that says yes to other things.
    #[test]
    fn a_loss_is_asked_about_and_enter_keeps_it() {
        let lose = r#"{"seq":100,"at":1798000130000,"type":"swarm","step":"would_lose","what":["the result (7 changes to files)","orders (3 files)"]}"#;
        let ask = || {
            let mut app = play("swarm-plan");
            press(&mut app, Code::Escape);
            app.event(serde_json::from_str::<Event>(lose).unwrap());
            picture(&mut app, 80, 24);
            app.take_commands();
            app
        };
        let mut app = ask();
        insta::assert_snapshot!(picture(&mut app, 80, 24));
        press(&mut app, Code::Enter);
        assert!(orders(&mut app).is_empty());
        let mut app = ask();
        press(&mut app, Code::Char('y'));
        assert_eq!(orders(&mut app), [SwarmOrder::Discard { sure: true }]);
    }
}
