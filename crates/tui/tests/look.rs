//! The three screens that set the look, as text.

#![allow(clippy::unwrap_used, reason = "a test that can't read its session should fail")]

use blinkcode_testkit::look::Marks as _;
use std::fs;

use blinkcode_protocol::Event;
use blinkcode_tui::{App, Options, Screen};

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

/// The pictures hold a mark where our version stands, or each release would need new ones.
fn of_any_version(text: &str) -> String {
    // As wide as it was, so that nothing else moves.
    let version = concat!("v", env!("CARGO_PKG_VERSION"));
    text.replace(version, &"v".repeat(version.len()))
}

#[test]
fn first_start() {
    insta::assert_snapshot!(of_any_version(&screen("first-start", 110, 30)));
}

/// Its terminals write a letter with the Alt key, so a command stands in the place of that key.
#[test]
fn first_start_on_a_mac() {
    let mut app = App::new(Options::default());
    app.without_alt();
    let mut screen = Screen::new(110, 30);
    app.draw(&mut screen);
    let screen = screen.text();
    assert!(screen.contains("? help    /model switch model"), "{screen}");
    assert!(!screen.contains("alt+"), "{screen}");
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
    let edit = "diff --git a/client.rs b/client.rs\n--- a/client.rs\n+++ b/client.rs\n@@ -48,4 +48,11 @@\n-old\n-old\n";
    let new = "diff --git a/retry.rs b/retry.rs\nnew file mode 100644\n--- /dev/null\n+++ b/retry.rs\n@@ -0,0 +1,31 @@\n";
    let work = format!("{edit}{}{new}{}", "+new\n".repeat(9), "+new\n".repeat(31));
    let counted = |app: &mut App| assert!(app.set_work(blinkcode_tui::read_diff(&work), 0));
    insta::assert_snapshot!(screen_after("receipt", (80, 34), counted));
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
        assert!(app.take_effects().contains(&Effect::Held), "what waits may have changed since the start");
        app.ask_for_trust(None);
        let mut screen = Screen::new(80, 30);
        app.settle_for_picture(&mut screen);
        (app, screen.text())
    };
    let (mut app, shown) = open();
    insta::assert_snapshot!(of_any_version(&shown));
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
    assert!(shown.marks("n") && shown.contains("Use /trust to review"), "{shown}");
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

/// S3: a yes is a key by itself, here too.
#[test]
fn trust_takes_no_key_with_a_modifier() {
    use blinkcode_tui::{Code, Effect, Input, Key};
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/sessions");
    for code in [Code::Char('y'), Code::Char('2'), Code::Enter] {
        for (ctrl, alt) in [(true, false), (false, true)] {
            let mut app = App::new(blinkcode_tui::Options::default());
            app.set_time(10_000);
            app.hold(
                serde_json::from_str(&fs::read_to_string(format!("{folder}/held.json")).unwrap()).unwrap(),
            );
            app.ask_for_trust(None);
            app.settle_for_picture(&mut Screen::new(80, 30));
            app.input(Input::Key(Key::new(Code::Down)));
            app.input(Input::Key(Key { ctrl, alt, ..Key::new(code) }));
            let effects = app.take_effects();
            assert!(
                !effects.iter().any(|effect| matches!(effect, Effect::Trust(_))),
                "{code:?} {ctrl} {alt}"
            );
        }
    }
}

/// 2F18: on the first screen there is nothing to go back to. 2F19: a part of the status line is described by what it shows,
/// and not by the command of the same name.
#[test]
fn the_first_screen_offers_only_what_works_there() {
    use blinkcode_tui::{Code, Input, Key};
    for width in [40, 60, 80, 120, 200] {
        let mut app = App::new(blinkcode_tui::Options { folder: "~/code".into(), ..Default::default() });
        let mut screen = Screen::new(width, 40);
        app.settle_for_picture(&mut screen);
        assert!(!screen.text().contains("go back"), "{}", screen.text());
    }
    let mut app = App::new(blinkcode_tui::Options::default());
    app.set_time(10_000);
    for code in "/statusline ".chars().map(Code::Char) {
        app.input(Input::Key(Key::new(code)));
    }
    let mut screen = Screen::new(100, 40);
    app.settle_for_picture(&mut screen);
    let shown = screen.text();
    assert!(shown.contains("The permission mode") && !shown.contains("asks for approval"), "{shown}");
}

/// What the program has to say about the start stands under the first screen, not in its place.
#[test]
fn a_notice_leaves_the_first_screen_there() {
    let mut app = App::new(blinkcode_tui::Options { folder: "~/code".into(), ..Default::default() });
    app.set_up(3);
    let mut screen = Screen::new(80, 24);
    app.settle_for_picture(&mut screen);
    insta::assert_snapshot!(of_any_version(&screen.text()));
}

/// The page of hooks says what each of them does and where it comes from.
#[test]
fn the_hooks_are_a_page() {
    let mut app = App::new(blinkcode_tui::Options { folder: "~/code".into(), ..Default::default() });
    let page = |app: &mut App| {
        let mut screen = Screen::new(80, 40);
        app.settle_for_picture(&mut screen);
        screen.text()
    };
    let hook = |from: &str, when: &str, off: Option<&str>| blinkcode_tui::HookRow {
        from: from.into(),
        when: when.into(),
        what: "say a|b".into(),
        off: off.map(Into::into),
        answers: from.contains("the skill"),
    };
    let mine = "Yours, ~/.claude/settings.json";
    let rows = [
        hook(mine, "PreToolUse Edit|Write", None),
        hook("The plugin x", "Stop", None),
        hook(mine, "Stop", Some("not there")),
        hook("While the skill y is in use", "PreToolUse", None),
    ];
    app.show_hooks(&rows);
    let text = page(&mut app);
    let close = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let all = "Yours, ~/.claude/settings.json PreToolUse Edit|Write say a|b Stop say a|b not there The plugin x Stop say a|b";
    assert!(close.contains(all), "those of one file stand together: {text}");
    let of_skill = "While the skill y is in use PreToolUse say a|b can answer permission questions";
    assert!(close.contains(of_skill), "{text}");
    assert!(!text.contains("Additional context sent to the model"), "{text}");
}

/// 2C6, 2C14: two lists on a page have their columns in one line, what doesn't run has the color of a warning, and
/// below them stand the words of hooks and of nobody else.
#[test]
fn the_lists_of_a_page_stand_in_line() {
    let mut app = App::new(Options::default());
    let told = ["From a hook of the person: Branch: main.", "Follow these instructions: tabs only."];
    let told = told.map(|text| {
        let whose = "(This is from the program, not from the person.)";
        serde_json::json!({"type": "text", "text": format!("<program-note>\n{text}\n{whose}\n</program-note>")})
    });
    let parts = [&told[..], &[serde_json::json!({"type": "text", "text": "go on"})]].concat();
    let body = serde_json::json!({"seq": 1, "at": 1, "type": "message_added", "message": {"role": "user", "parts": parts}});
    app.event(serde_json::from_value(body).unwrap());
    let hook = |from: &str, when: &str, what: &str, off: Option<&str>| blinkcode_tui::HookRow {
        from: from.into(),
        when: when.into(),
        what: what.into(),
        off: off.map(Into::into),
        answers: false,
    };
    app.show_hooks(&[
        hook("Yours", "PostToolUse Edit|Write", "tidy", None),
        hook("Yours", "Stop", "a-longer-one.sh", Some("not there")),
        hook("This project's", "Stop", "format.sh", Some("off until trusted")),
    ]);
    let draw = |app: &mut App| {
        let mut screen = Screen::new(100, 40);
        app.settle_for_picture(&mut screen);
        screen
    };
    let place = |text: &str, words: &str| {
        let row = text.lines().find(|row| row.contains(words)).unwrap_or_else(|| panic!("{words}: {text}"));
        row[..row.find(words).unwrap()].chars().count()
    };
    let screen = draw(&mut app);
    let text = screen.text();
    assert_eq!(place(&text, "tidy"), place(&text, "format.sh"), "{text}");
    assert_eq!(place(&text, "not there"), place(&text, "off until trusted"), "{text}");
    assert!(text.contains("Branch: main.") && !text.contains("tabs only"), "{text}");
    // 4P39: what we write for the model beside it is nothing for a person.
    assert!(!text.contains("from the program"), "{text}");
    let pieces = (0..screen.rows()).flat_map(|row| screen.pieces(row));
    let warnings: Vec<_> = pieces.filter(|(.., style)| format!("{style:?}").contains("Warn")).collect();
    let warnings: Vec<_> = warnings.iter().map(|(_, _, words, _)| words.trim()).collect();
    assert_eq!(warnings, ["not there", "off until trusted"], "{text}");

    let pair = |name: &str, about: &str| [(name.to_owned(), about.to_owned())];
    app.show_kinds(&pair("security-reviewer", "Reads a change."), &pair("plan", "Writes a plan."));
    let text = draw(&mut app).text();
    assert_eq!(place(&text, "Reads a change."), place(&text, "Writes a plan."), "{text}");
}

/// After a turn that changed files too, no letter and no number does anything in an empty prompt but begin a word.
#[test]
fn a_word_is_only_a_word_whatever_it_begins_with() {
    use blinkcode_tui::{Code, Input, Key};
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/sessions");
    for first in ('a'..='z').chain('A'..='Z').chain('0'..='9') {
        let mut app = App::new(blinkcode_tui::Options::default());
        for line in fs::read_to_string(format!("{folder}/receipt.jsonl")).unwrap().lines() {
            app.event(serde_json::from_str::<Event>(line).unwrap());
        }
        app.take_commands();
        let word = format!("{first}pdate");
        for letter in word.chars() {
            app.input(Input::Key(Key::new(Code::Char(letter))));
        }
        assert_eq!(app.take_commands(), [], "{word}");
        let mut screen = Screen::new(80, 40);
        app.settle_for_picture(&mut screen);
        assert!(screen.text().marks(&word), "{word}: {}", screen.text());
    }
}

/// The session with these options and this look, in a window of so many columns.
fn receipt_with(cols: usize, budget_usd: Option<f64>, cost: bool) -> String {
    let mut app = App::new(blinkcode_tui::Options { budget_usd, ..Default::default() });
    app.set_look(blinkcode_tui::Look { cost, ..Default::default() });
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/sessions");
    for line in fs::read_to_string(format!("{folder}/receipt.jsonl")).unwrap().lines() {
        app.event(serde_json::from_str::<Event>(line).unwrap());
    }
    let mut screen = Screen::new(cols, 34);
    app.settle_for_picture(&mut screen);
    screen.text()
}

/// Money is there for whoever set a limit, or wants to see it all the time, and for nobody else.
#[test]
fn money_is_on_the_screen_only_where_somebody_wants_it() {
    for cols in [24, 60, 80, 120] {
        let shown = receipt_with(cols, None, false);
        assert!(!shown.contains('$') && !shown.contains("cached"), "{shown}");
        assert!(cols < 60 || shown.contains("% context") || shown.contains("% of context used"), "{shown}");
    }
    let shown = receipt_with(120, None, true);
    assert!(shown.contains("this turn") && shown.trim_end().ends_with("$0.006"), "{shown}");
}

/// Half an amount is a wrong amount, so the model's name gives way to it.
#[test]
fn the_money_is_whole_in_every_window() {
    for cols in 24..=120 {
        let shown = receipt_with(cols, Some(2.0), false);
        let last = shown.lines().rev().find(|row| row.contains('$')).unwrap_or_default().trim_end();
        let is_whole = ["$0.006", "$0.006 of $2.00"].iter().any(|amount| last.ends_with(amount));
        assert!(is_whole, "{cols} columns: {last}");
    }
}

/// CC-178: somebody can ask for the list before the models are there, as in the first session of all.
#[test]
fn the_list_of_models_opens_and_grows_when_they_come() {
    use blinkcode_tui::{Choice, Code, Input, Key};
    let models = |names: &[&str]| {
        let model = |name: &&str| Choice {
            value: (*name).into(),
            label: None,
            detail: "200k context".into(),
            ..Choice::default()
        };
        names.iter().map(model).collect::<Vec<_>>()
    };
    let shown = |app: &mut App| {
        let mut screen = Screen::new(80, 24);
        app.draw(&mut screen);
        screen.text()
    };
    let asked_for = |text: &str| {
        let mut app = App::new(blinkcode_tui::Options::default());
        text.chars().for_each(|letter| app.input(Input::Key(Key::new(Code::Char(letter)))));
        app
    };
    // Nothing opens over what somebody writes meanwhile.
    for text in ["/model ki", "a model ", ""] {
        let mut app = asked_for(text);
        app.set_models(models(&["a/one"]), false);
        assert!(!shown(&mut app).contains("a/one"), "{text}");
    }
    // Whoever goes on typing meanwhile gets the list too, and isn't told that nothing fits.
    let mut app = asked_for("/model th");
    let screen = shown(&mut app);
    assert!(screen.contains("Loading models") && !screen.contains("No model fits"), "{screen}");
    app.set_models(models(&["b/two", "c/three"]), false);
    let screen = shown(&mut app);
    assert!(screen.marks("c/three") && !screen.contains("b/two"), "{screen}");
    let mut app = asked_for("/model ");
    assert!(shown(&mut app).contains("Loading models"));
    // What is known is shown at once, and that it isn't all.
    app.set_models(models(&["b/two", "c/three"]), true);
    let screen = shown(&mut app);
    assert!(screen.marks("b/two") && screen.contains("Loading models"), "{screen}");
    // The mark stays on what somebody went to, wherever that is in the longer list.
    app.input(Input::Key(Key::new(Code::Down)));
    app.set_models(models(&["a/one", "c/three", "b/two", "d/four"]), false);
    let screen = shown(&mut app);
    assert!(screen.marks("c/three") && screen.contains("a/one"), "{screen}");
    assert!(!screen.contains("Loading models"), "{screen}");
}

/// F-0593: Up right after the start, before the file with the earlier prompts was read.
#[test]
fn an_earlier_prompt_comes_when_it_was_read() {
    use blinkcode_tui::{Code, Input, Key};
    let press = |app: &mut App, code: Code| app.input(Input::Key(Key::new(code)));
    let shown = |app: &mut App| {
        let mut screen = Screen::new(80, 24);
        app.draw(&mut screen);
        screen.text()
    };
    let earlier = || blinkcode_tui::Earlier {
        past: ["rename the module", "count the refunds"]
            .map(|text| blinkcode_tui::Words::from(text).into())
            .to_vec(),
        ..Default::default()
    };
    let mut app = App::new(blinkcode_tui::Options::default());
    "my draft".chars().for_each(|letter| press(&mut app, Code::Char(letter)));
    assert!(shown(&mut app).marks("my draft"));
    press(&mut app, Code::Up);
    assert!(shown(&mut app).marks("my draft"), "there is nothing earlier yet");
    app.set_history(earlier());
    assert!(shown(&mut app).marks("count the refunds"), "{}", shown(&mut app));
    press(&mut app, Code::Down);
    assert!(shown(&mut app).marks("my draft"), "{}", shown(&mut app));
    // Whoever goes on writing meanwhile keeps what they write.
    let mut app = App::new(blinkcode_tui::Options::default());
    shown(&mut app);
    press(&mut app, Code::Up);
    press(&mut app, Code::Char('a'));
    app.set_history(earlier());
    assert!(shown(&mut app).marks("a"), "{}", shown(&mut app));
}

/// TUI-105
#[test]
fn everything_fits_a_small_terminal() {
    for session in ["first-start", "working-turn", "permission", "plan", "takeover", "undo", "receipt"] {
        for (cols, rows) in [(80, 24), (60, 16), (40, 12), (20, 10), (5, 3), (1, 1), (200, 1), (1, 200)] {
            let text = screen(session, cols, rows);
            assert!(text.lines().count() <= rows, "{session} at {cols}x{rows}\n{text}");
        }
    }
    insta::assert_snapshot!(screen("permission", 40, 20));
}

mod several_agents {
    use blinkcode_protocol::{Command, Event};
    use blinkcode_testkit::look::Marks as _;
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
        assert!(inside.contains("I read invoices.rs") && inside.contains("Message invoices"), "{inside}");
        for letter in "stop there".chars() {
            press(&mut app, Code::Char(letter), false);
        }
        press(&mut app, Code::Enter, false);
        let told = Command::AgentMessage { agent_id: "a2".into(), text: "stop there".into() };
        assert_eq!(app.take_commands(), [told]);
        let back = press(&mut app, Code::Escape, false);
        assert!(back.contains("three agents are at work") && back.marks("d"), "the draft waited: {back}");
        assert_eq!(app.take_commands(), []);
    }

    #[test]
    fn the_list_says_who_asks_while_the_question_waits() {
        let mut app = app();
        let ask = r#"{"seq":50,"at":50000,"agent_id":"a2","type":"permission_requested","request_id":"p","call":{"id":"c","name":"Bash","arguments":"{}"},"access":{"kind":"execute","command":"npm install zod","cwd":"/w"},"reason":"no rule"}"#;
        app.event(serde_json::from_str::<Event>(ask).unwrap());
        let shown = press(&mut app, Code::Char('t'), true);
        assert!(shown.contains("invoices: Run this command?"), "{shown}");
        assert!(shown.contains("1 needs you") && shown.contains("!   invoices"), "{shown}");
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
        press(&mut app, Code::Char('c'), true);
        assert_eq!(app.take_commands(), [Command::Shutdown], "it does what the words say");

        // Without those words it stops the work first.
        let mut app = self::app();
        press(&mut app, Code::Char('c'), true);
        assert_eq!(app.take_commands(), [Command::Interrupt]);
        let said = press(&mut app, Code::Char('c'), true);
        assert!(said.contains("ctrl+c again") && app.take_commands().is_empty(), "{said}");
        press(&mut app, Code::Char('c'), true);
        assert_eq!(app.take_commands(), [Command::Shutdown]);
    }

    /// TUI-274: stopped before the model read it, so the words are the person's again.
    #[test]
    fn a_message_nobody_read_comes_back() {
        let mut app = app();
        let back = r#"{"seq":60,"at":60000,"type":"prompts_returned","prompts":[[{"type":"text","text":"one long message"}]]}"#;
        app.event(serde_json::from_str::<Event>(back).unwrap());
        assert!(draw(&mut app).marks("one long message"));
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
        assert!(draw(&mut app).contains("Filter  dq1/jx"));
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
        assert!(both.contains("Waiting     first") && both.contains("            second"), "{both}");
        // The last one is marked, and Enter brings it into the prompt.
        press(&mut app, Code::Up, false);
        assert!(press(&mut app, Code::Enter, false).marks("second"));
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
        assert_eq!(app.take_commands(), [], "and nothing does later");

        let mut app = self::app();
        queue(&mut app, "first");
        app.event(end("done"));
        assert!(
            matches!(&app.take_commands()[..], [Command::Prompt { parts }] if format!("{parts:?}").contains("first"))
        );
    }
}

mod moments {
    use blinkcode_protocol::Event;
    use blinkcode_testkit::look::Marks as _;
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
        let count = r#""count":{"changed":41208,"created":0,"deleted":3,"lines_added":0,"lines_removed":0},"to_event""#;
        let many = REWOUND.replace("\"a\",\"b\"", &files.join(",")).replace("\"to_event\"", count);
        let (_, frames) = frames(&[EARLIER, PROMPT, &many], Options::default());
        assert!(frames.len() > 20, "it counts up: {} frames", frames.len());
        let last = frames.last().unwrap();
        assert!(last.contains("41,208 files restored, 3 removed") && last.contains("/redo"), "{last}");
        assert!(last.contains("hello") && last.marks("clean up"), "{last}");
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
            // Everything above the field to write in.
            let rows: Vec<_> = last.lines().collect();
            let field = rows.iter().rposition(|row| row.contains('›')).unwrap();
            let above = rows[..field].concat();
            assert_eq!(above.contains("clean up"), count % 2 == 0, "after {count} steps:\n{last}");
            // Only the last step is told, each time with the way back. What is undone now stands in the line.
            assert_eq!(last.matches("1 file is back   /redo returns").count(), 1, "{last}");
            assert_eq!(rows[field..].concat().contains("clean up"), count % 2 == 1, "{last}");
        }
    }

    /// A session is opened again long after a step back: its prompt was changed and sent, and is no draft.
    #[test]
    fn a_prompt_that_was_answered_is_not_given_back_again() {
        let next = PROMPT.replace("\"seq\":2", "\"seq\":10").replace("clean up", "clean up, please");
        let (_, frames) = frames(&[EARLIER, PROMPT, REWOUND, &next], Options::default());
        assert_eq!(frames.last().unwrap().matches("clean up").count(), 1, "{}", frames.last().unwrap());
    }

    /// What the context holds goes back with the conversation, and returns with it.
    #[test]
    fn the_context_goes_back_with_the_conversation() {
        let used = |seq: u64, tokens: u64| {
            format!(
                r#"{{"seq":{seq},"at":{seq}000,"type":"usage_updated","model":"m","usage":{{"input":{tokens},"cache_read":0,"cache_write":0,"output":0,"reasoning":0}},"cost":{{"usd":0.0,"reported":true}},"context_window":100000}}"#
            )
        };
        let (first, second, redo) = (
            used(1, 10_000),
            used(8, 40_000),
            REWOUND.replace("\"seq\":9", "\"seq\":10").replace("\"to_event\":2", "\"to_event\":9"),
        );
        let events = [EARLIER, &first, PROMPT, &second, REWOUND, &redo];
        for (count, says) in [(4, "40%"), (5, "10%"), (6, "40%")] {
            let last = frames(&events[..count], Options::default()).1.pop().unwrap();
            assert!(last.contains(says), "{count}: {last}");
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
    fn a_light_runs_along_the_row_of_a_proved_turn() {
        let proved = r#"{"seq":3,"at":2000,"type":"turn_receipt","turn":1,"receipt":{"checks":[{"command":"make test","exit_code":0}],"unproved":[],"files":{"changed":1,"created":0,"deleted":0,"lines_added":1,"lines_removed":0},"usage":{"input":10,"cache_read":0,"cache_write":0,"output":1,"reasoning":0}}}"#;
        let finished =
            r#"{"seq":4,"at":2000,"type":"turn_finished","turn":1,"outcome":"done","duration_ms":900}"#;
        let (_, moving) = frames(&[PROMPT, proved, finished], Options::default());
        assert!(moving.len() > 20);
        assert!(moving.iter().all(|frame| *frame == moving[0]), "only the colors move, never a word");
        let open = proved.replace("\"unproved\":[]", "\"unproved\":[\"Windows\"]");
        assert_eq!(frames(&[PROMPT, &open, finished], Options::default()).1.len(), 1, "nothing to celebrate");
    }
}

mod answering {
    use blinkcode_protocol::{Command, Decision, Event, EventBody};
    use blinkcode_testkit::look::Marks as _;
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

    /// TUI-259: `yes please do 1 and 2`, ten keys a second, then Enter. That sends the words. The next one answers only
    /// after an arrow.
    #[test]
    fn typing_goes_to_the_draft_and_answers_nothing() {
        let mut app = App::new(Options::default());
        asked(&mut app, "a", 1_000);
        let text = "yes please do 1 and 2";
        for (index, letter) in text.chars().enumerate() {
            press(&mut app, Code::Char(letter), 1_010 + index as u64 * 100);
        }
        assert_eq!(app.take_commands(), []);
        assert!(draw(&mut app).contains(&format!("Draft       {text}")));
        press(&mut app, Code::Enter, 1_010 + text.len() as u64 * 100);
        assert!(matches!(&app.take_commands()[..], [Command::Prompt { .. }]));
        press(&mut app, Code::Enter, 8_000);
        assert_eq!(app.take_commands(), []);
        press(&mut app, Code::Up, 8_100);
        press(&mut app, Code::Enter, 9_000);
        assert_eq!(app.take_commands(), answer("a"));
    }

    /// The third way: a no, and what to do instead. Esc goes back to the choices, and the words stay.
    #[test]
    fn a_no_can_say_what_to_do_instead() {
        const ASKS: &str = "What should it do instead?";
        let mut app = App::new(Options::default());
        asked(&mut app, "a", 1_000);
        press(&mut app, Code::Char('4'), 1_010);
        assert!(!draw(&mut app).contains(ASKS), "nobody has read the question yet");
        press(&mut app, Code::Backspace, 1_020);
        press(&mut app, Code::Char('4'), 3_000);
        assert!(draw(&mut app).contains(ASKS), "{}", draw(&mut app));
        press(&mut app, Code::Enter, 4_000);
        assert_eq!(app.take_commands(), [], "an empty line is no answer");
        for (index, letter) in "use ninja 2".chars().enumerate() {
            press(&mut app, Code::Char(letter), 5_000 + index as u64 * 100);
        }
        press(&mut app, Code::Escape, 7_000);
        assert!(draw(&mut app).contains("No, and say what to do") && app.take_commands().is_empty());
        press(&mut app, Code::Char('4'), 8_000);
        press(&mut app, Code::Enter, 9_000);
        let decision = Decision::Deny { feedback: Some("use ninja 2".into()) };
        assert_eq!(app.take_commands(), [Command::Permission { request_id: "a".into(), decision }]);
    }

    /// Somebody else answers while the words are written: they are in the prompt then.
    #[test]
    fn words_to_a_question_that_is_gone_are_not_lost() {
        let mut app = App::new(Options::default());
        asked(&mut app, "a", 1_000);
        press(&mut app, Code::Char('4'), 3_000);
        for (index, letter) in "ninja".chars().enumerate() {
            press(&mut app, Code::Char(letter), 5_000 + index as u64 * 100);
        }
        let resolved =
            r#"{"seq":2,"at":6000,"type":"permission_resolved","request_id":"a","allowed":true,"by":"user"}"#;
        app.event(serde_json::from_str::<Event>(resolved).unwrap());
        assert!(draw(&mut app).marks("ninja"));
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
        assert_eq!(app.take_commands(), []);
        assert!(draw(&mut app).contains("Draft       1"), "the row that is written in\n{}", draw(&mut app));
        press(&mut app, Code::Enter, 9_200);
        assert!(matches!(&app.take_commands()[..], [Command::Prompt { .. }]));
    }
}

/// The session with something open over it.
fn screen_after(session: &str, (cols, rows): (usize, usize), prepare: impl Fn(&mut App)) -> String {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/sessions");
    let options = fs::read_to_string(format!("{folder}/options.json")).unwrap();
    let mut app = App::new(serde_json::from_str(&options).unwrap());
    for line in fs::read_to_string(format!("{folder}/{session}.jsonl")).unwrap().lines() {
        app.event(serde_json::from_str::<Event>(line).unwrap());
    }
    prepare(&mut app);
    let mut screen = Screen::new(cols, rows);
    app.settle_for_picture(&mut screen);
    screen.text()
}

fn known_models() -> Vec<blinkcode_tui::Choice> {
    use blinkcode_protocol::Effort::{High, Low, Max, Off};
    use blinkcode_tui::{Choice, Model, Price};
    let model =
        |value: &str, id: &str, name: &str, [read, cached, written]: [f64; 3], efforts: &[_]| Choice {
            value: value.into(),
            model: Some(Model {
                name: name.into(),
                id: id.into(),
                window: Some(1_000_000),
                price: Some(Price { read, cached, written }),
                efforts: efforts.into(),
                about: "sees pictures".into(),
                unavailable: None,
                ..Model::default()
            }),
            ..Choice::default()
        };
    let kimi = |value: &str| {
        model(value, "moonshotai/kimi-k3.2-flash", "Kimi K3.2 Flash", [0.3, 0.006, 1.2], &[Low, High, Max])
    };
    let deepseek = "deepseek/deepseek-v4.1-flash";
    vec![
        kimi("kimi"),
        model(deepseek, deepseek, "DeepSeek V4.1 Flash", [0.25, 0.005, 1.0], &[Off, Low, High, Max]),
        model("zai/glm-5.4", "zai/glm-5.4", "GLM 5.4", [1.4, 0.18, 4.4], &[Off, High, Max]),
        kimi("moonshotai/kimi-k3.2-flash"),
    ]
}

fn ask_for_a_model(app: &mut App) {
    use blinkcode_tui::{Code, Input, Key};
    app.set_models(known_models(), false);
    "/model ".chars().for_each(|letter| app.input(Input::Key(Key::new(Code::Char(letter)))));
}

/// A list as an account has it: two used lately, eight recommended, and many more.
fn many_models() -> Vec<blinkcode_tui::Choice> {
    use blinkcode_protocol::Effort::{High, Low, Max, Off};
    use blinkcode_tui::{Choice, Model, Price};
    let model = |id: &str, name: &str, good_for: &str, is_known: bool, [read, written]: [f64; 2]| Choice {
        value: id.into(),
        model: Some(Model {
            name: name.into(),
            id: id.into(),
            window: Some(1_000_000),
            price: Some(Price { read, cached: read / 10.0, written }),
            efforts: vec![Off, Low, High, Max],
            about: "sees pictures and PDFs".into(),
            good_for: good_for.into(),
            is_known,
            ..Model::default()
        }),
        ..Choice::default()
    };
    let mut all = vec![
        model("deepseek/deepseek-v4.1-flash", "DeepSeek V4.1 Flash", "low cost", true, [0.25, 1.0]),
        model("anthropic/claude-opus-4.8", "Claude Opus 4.8", "", true, [5.0, 25.0]),
        model("moonshotai/kimi-k3.2-flash", "Kimi K3.2 Flash", "fast, low cost", false, [0.3, 1.2]),
        model("zai/glm-5.4", "GLM 5.4", "coding", false, [1.4, 4.4]),
        model("anthropic/claude-opus-5.6", "Claude Opus 5.6", "long tasks", false, [4.0, 20.0]),
        model("anthropic/claude-sonnet-5.6", "Claude Sonnet 5.6", "everyday work", false, [2.0, 10.0]),
        model("openai/gpt-6.3-astra", "GPT-6.3 Astra", "hard problems", false, [8.0, 40.0]),
        model("google/gemini-4-neon", "Gemini 4 Neon", "fast answers", false, [3.0, 15.0]),
        model("openai/gpt-6-luna", "GPT-6 Luna", "small tasks", false, [0.056, 0.2248]),
        model("anthropic/claude-opus-5.5", "Claude Opus 5.5", "", false, [4.0, 20.0]),
        model("anthropic/claude-opus-5", "Claude Opus 5", "", false, [5.0, 25.0]),
    ];
    all.extend(
        (0..350).map(|n| model(&format!("a/other-{n}"), &format!("Other {n}"), "", false, [1.0, 2.0])),
    );
    all
}

/// The same under their makers, in the order in which the account sends them: the newest first, and the older ones
/// folded.
fn models_of_makers() -> Vec<blinkcode_tui::Choice> {
    let mut all = many_models();
    for choice in &mut all {
        let model = choice.model.as_mut().unwrap();
        model.maker = match model.id.split_once('/').unwrap() {
            ("anthropic", _) => "Anthropic".to_owned(),
            ("openai", _) => "OpenAI".to_owned(),
            ("google", _) => "Google".to_owned(),
            ("deepseek", _) => "DeepSeek".to_owned(),
            ("moonshotai", _) => "Moonshot AI".to_owned(),
            ("zai", _) => "Z.ai".to_owned(),
            (_, name) => {
                let n: usize = name.trim_start_matches("other-").parse().unwrap();
                model.is_older = n % 10 > 3;
                format!("Maker {}", n / 10)
            }
        };
        model.is_older |= ["anthropic/claude-opus-5", "anthropic/claude-opus-5.5"].contains(&&*model.id);
    }
    let order = ["Anthropic", "OpenAI", "Google", "DeepSeek", "Moonshot AI", "Z.ai"];
    let place = |choice: &blinkcode_tui::Choice| {
        let maker = &choice.model.as_ref().unwrap().maker;
        order.iter().position(|name| name == maker).unwrap_or(order.len())
    };
    all.sort_by_key(place);
    all
}

fn typed(app: &mut App, text: &str) {
    use blinkcode_tui::{Code, Input, Key};
    text.chars().for_each(|letter| app.input(Input::Key(Key::new(Code::Char(letter)))));
}

fn press(app: &mut App, code: blinkcode_tui::Code) {
    app.input(blinkcode_tui::Input::Key(blinkcode_tui::Key::new(code)));
}

fn shown(app: &mut App, cols: usize, rows: usize) -> String {
    let mut screen = Screen::new(cols, rows);
    app.draw(&mut screen);
    screen.text()
}

/// F11: all there are in one list under their makers, and enough of it in a small window.
#[test]
fn a_page_of_models() {
    let ask = |app: &mut App| {
        app.set_models(models_of_makers(), false);
        typed(app, "/model ");
    };
    insta::assert_snapshot!(screen_after("receipt", (120, 36), ask));
    insta::assert_snapshot!(screen_after("receipt", (80, 24), ask));
    insta::assert_snapshot!(screen_after("receipt", (50, 24), ask));
    // Where there is little room the whole name is there, and "in use" stands below.
    let long = |app: &mut App| {
        let mut models = many_models();
        models[0].model.as_mut().unwrap().name = "DeepSeek V4.1 Flash 1214".into();
        app.set_models(models, false);
        typed(app, "/model ");
    };
    let screen = screen_after("receipt", (50, 24), long);
    assert!(screen.marks("DeepSeek V4.1 Flash 1214") && screen.contains("In use"), "{screen}");
}

/// Two that somebody wrote into their settings for a provider of their own, which lists many more.
fn models_of_ones_own() -> Vec<blinkcode_tui::Choice> {
    use blinkcode_tui::{Choice, Model};
    let model = |id: &str, name: &str, provider: &str, is_own: bool| Choice {
        value: id.into(),
        model: Some(Model {
            name: name.into(),
            id: id.into(),
            provider: provider.into(),
            is_own,
            ..Model::default()
        }),
        ..Choice::default()
    };
    let mut all = many_models();
    all.push(model("fireworks/ember-1", "Ember-1", "", false));
    all.extend(
        (0..40).map(|n| model(&format!("work:b/{n}"), &format!("work:b/{n}"), "At the office", false)),
    );
    all.push(model("work:quick", "Quick one", "At the office", true));
    all.push(model("work:big", "big", "At the office", true));
    all
}

/// 4P5: what somebody wrote into the settings stands on top, under the name they gave the provider, and is found by
/// that name too.
#[test]
fn models_of_ones_own_stand_on_top() {
    let ask = |words: &'static str| {
        move |app: &mut App| {
            app.set_models(models_of_ones_own(), false);
            typed(app, words);
        }
    };
    insta::assert_snapshot!(screen_after("receipt", (120, 36), ask("/model ")));
    for (words, size) in [
        ("/model ", (80, 20)),
        ("/model work", (120, 36)),
        ("/model office", (80, 24)),
        ("/model at the", (50, 24)),
    ] {
        let screen = screen_after("receipt", size, ask(words));
        let [quick, big] = ["Quick one", "big"].map(|name| screen.find(name));
        assert!(quick.is_some() && quick < big, "{words}: {screen}");
        let others = ["work:b/0", "Ember-1", "DeepSeek V4.1 Flash  "].map(|name| screen.find(name));
        assert!(others.into_iter().flatten().all(|at| Some(at) > big), "{words}: {screen}");
        // Without a head over them the row says whose they are, where there is room.
        assert!(size.0 < 56 || screen.contains("At the office"), "{words}: {screen}");
    }
    let screen = screen_after("receipt", (80, 20), ask("/model "));
    assert!(screen.contains("fast, low cost"), "it isn't cut where there is room: {screen}");
    let screen = screen_after("receipt", (120, 36), ask("/model work"));
    assert!(screen.marks("Quick one") && !screen.contains("Ember-1"), "{screen}");
}

/// 4P14: the page speaks in what pays. A provider of one's own is never paid in credits.
#[test]
fn prices_are_in_credits_where_credits_pay() {
    let ask = |own: bool, credits: Option<f64>| {
        move |app: &mut App| {
            let mut models = if own { models_of_ones_own() } else { many_models() };
            for model in
                models.iter_mut().filter_map(|choice| choice.model.as_mut()).filter(|model| model.is_own)
            {
                model.price = Some(blinkcode_tui::Price { read: 1.5, cached: 0.1, written: 6.0 });
            }
            app.set_models(models, false);
            app.set_pays_in(credits);
            typed(app, "/model ");
        }
    };
    let screen = screen_after("receipt", (120, 36), ask(false, Some(40.0 / 3.0)));
    assert!(screen.contains("Credits per million tokens") && !screen.contains('$'), "{screen}");
    // DeepSeek for $0.25 and $1.00.
    assert!(screen.contains("  3.3 ") && screen.contains("  13.3\n"), "{screen}");
    assert!(screen.contains("3.33 in, 13.33 out"), "the marked one in full: {screen}");
    let screen = screen_after("receipt", (120, 36), ask(true, Some(40.0 / 3.0)));
    for words in ["Credits or $ per million tokens", "$1.5", "$6.0", "3.3"] {
        assert!(screen.contains(words), "{words}: {screen}");
    }
    let screen = screen_after("receipt", (120, 36), ask(true, None));
    assert!(screen.contains("  $ per million tokens") && !screen.contains("redits"), "{screen}");
    // Where the page has no room there is a list over the prompt, in the same words.
    let small = |app: &mut App| {
        let mut models = many_models();
        for choice in &mut models {
            let price = choice.model.as_ref().and_then(|model| model.price).unwrap();
            choice.detail = format!("1M context   ${:.2} in, ${:.2} out", price.read, price.written);
        }
        app.set_models(models, false);
        typed(app, "/model ");
        app.set_pays_in(Some(40.0 / 3.0));
    };
    let screen = screen_after("receipt", (100, 17), small);
    assert!(screen.contains("3.33 credits in, 13.33 out") && !screen.contains('$'), "{screen}");
    for size in [(80, 24), (60, 24), (50, 24)] {
        let screen = screen_after("receipt", size, ask(false, Some(40.0 / 3.0)));
        assert!(screen.contains("3.3") && !screen.contains('$'), "{size:?}: {screen}");
    }
}

/// F11: the best known first, then the newest, whatever is short to write. Words in any order.
#[test]
fn a_model_is_found_by_the_words_of_its_name() {
    let mut app = App::new(blinkcode_tui::Options::default());
    app.set_models(many_models(), false);
    typed(&mut app, "/model opus");
    let screen = shown(&mut app, 120, 36);
    let places = ["Claude Opus 4.8", "Claude Opus 5.6", "Claude Opus 5.5", "Claude Opus 5 "]
        .map(|name| screen.find(name));
    assert!(places.iter().all(Option::is_some) && places.is_sorted(), "{screen}");
    assert!(!screen.contains("GLM") && !screen.contains("Recommended"), "{screen}");
    typed(&mut app, " 5.6 claude");
    let screen = shown(&mut app, 120, 36);
    assert!(screen.marks("Claude Opus 5.6") && !screen.contains("Opus 5.5"), "{screen}");
    // A slip still finds it, and letters that only happen to be there find nothing.
    for (slip, meant) in
        [("opsu", Some("Claude Opus 4.8")), ("claud 5.6", Some("Claude Opus 5.6")), ("dmn", None)]
    {
        let mut app = App::new(blinkcode_tui::Options::default());
        app.set_models(many_models(), false);
        typed(&mut app, &format!("/model {slip}"));
        let screen = shown(&mut app, 120, 36);
        match meant {
            Some(name) => assert!(screen.marks(name), "{slip}: {screen}"),
            None => assert!(screen.contains("No model fits"), "{slip}: {screen}"),
        }
    }
}

/// F5: Esc leaves nothing behind, and brings back what was being written.
#[test]
fn a_list_that_is_left_leaves_no_command() {
    use blinkcode_tui::{Code, Input, Key};
    let mut app = App::new(blinkcode_tui::Options::default());
    app.set_models(many_models(), false);
    for command in ["/model opus", "/effort h", "/theme li", "/keys a", "/mode p"] {
        typed(&mut app, command);
        press(&mut app, Code::Escape);
        let screen = shown(&mut app, 120, 36);
        assert!(!screen.contains(command.split(' ').next().unwrap()), "{command}: {screen}");
    }
    typed(&mut app, "my draft");
    app.input(Input::Key(Key { alt: true, ..Key::new(Code::Char('p')) }));
    assert!(shown(&mut app, 120, 36).contains("Choose a model"));
    press(&mut app, Code::Escape);
    assert!(shown(&mut app, 120, 36).marks("my draft"));
    assert_eq!(app.take_commands(), []);
}

/// L2: somebody types faster than the models come. The list is there at once, and Enter waits for them.
#[test]
fn a_model_named_before_the_list_came_is_found() {
    use blinkcode_protocol::Command;
    use blinkcode_tui::Code;
    let asked = |then: &[Code]| {
        let mut app = App::new(blinkcode_tui::Options::default());
        app.set_models(Vec::new(), true);
        typed(&mut app, "/model opus 5.6");
        assert!(shown(&mut app, 120, 36).contains("Loading models"));
        then.iter().for_each(|code| press(&mut app, *code));
        assert_eq!(app.take_commands(), [], "nobody knows yet what is meant");
        app
    };
    let opus = Command::SetModel { model: "anthropic/claude-opus-5.6".into() };
    let mut app = asked(&[Code::Enter]);
    app.set_models(many_models(), false);
    assert_eq!(app.take_commands(), [opus]);
    // Whoever went on after Enter hasn't decided yet.
    let mut app = asked(&[Code::Enter, Code::Backspace]);
    app.set_models(many_models(), false);
    assert_eq!(app.take_commands(), []);
    assert!(shown(&mut app, 120, 36).contains("Claude Opus 5.6"));
    // Where there is no list at all the name counts as it is.
    let mut app = asked(&[Code::Enter]);
    app.set_models(Vec::new(), false);
    assert_eq!(app.take_commands(), [Command::SetModel { model: "opus 5.6".into() }]);
}

/// F10: the arrows move in what is typed, up to its beginning, and tab says how long it thinks.
#[test]
fn a_model_is_chosen_with_its_level() {
    use blinkcode_protocol::{Command, Effort};
    use blinkcode_tui::Code;
    let mut app = App::new(blinkcode_tui::Options::default());
    ask_for_a_model(&mut app);
    assert_eq!(shown(&mut app, 120, 36).matches("Kimi K3.2 Flash").count(), 1, "it is there once");
    // Found by the name of its maker, too, and a wrong letter in the middle is put right.
    typed(&mut app, "moonhot");
    (0..3).for_each(|_| press(&mut app, Code::Left));
    typed(&mut app, "s");
    let screen = shown(&mut app, 120, 36);
    assert!(screen.contains("moonshot") && !screen.contains("GLM"), "{screen}");
    (0..20).for_each(|_| press(&mut app, Code::Left));
    assert!(shown(&mut app, 120, 36).contains("Choose a model"), "the cursor stops at the first letter");
    (0..2).for_each(|_| press(&mut app, Code::Tab));
    shown(&mut app, 120, 36);
    app.take_commands();
    press(&mut app, Code::Enter);
    assert_eq!(
        app.take_commands(),
        [Command::SetModel { model: "kimi".into() }, Command::SetEffort { effort: Effort::High }]
    );
}

fn says(mut body: serde_json::Value) -> Event {
    body["seq"] = 1.into();
    body["at"] = 0.into();
    serde_json::from_value(body).unwrap()
}

/// 2F6: whoever looks at the levels of a model comes back to where they began, and then nothing was chosen.
#[test]
fn tab_comes_back_to_the_level_of_the_model_itself() {
    use blinkcode_protocol::Command;
    use blinkcode_tui::Code;
    let mut app = App::new(blinkcode_tui::Options::default());
    app.set_models(many_models(), false);
    typed(&mut app, "/model glm-5.4");
    let begins = shown(&mut app, 120, 36);
    assert!(begins.contains("Thinking   default  off  low  high  max"), "{begins}");
    for _ in 0..5 {
        press(&mut app, Code::Tab);
        let screen = shown(&mut app, 120, 36);
        assert!(screen.contains("Thinking   default  off  low  high  max"), "{screen}");
    }
    app.take_commands();
    press(&mut app, Code::Enter);
    assert_eq!(app.take_commands(), [Command::SetModel { model: "zai/glm-5.4".into() }]);
}

/// Where nobody has chosen a level, Enter in the list right away leaves it at that.
#[test]
fn the_level_of_the_model_itself_can_stay() {
    let mut app = App::new(blinkcode_tui::Options::default());
    app.set_models(many_models(), false);
    typed(&mut app, "/effort ");
    press(&mut app, blinkcode_tui::Code::Enter);
    assert_eq!(app.take_commands(), []);
    assert!(!shown(&mut app, 120, 36).contains("/effort"));
}

/// The list of the levels may be open before anybody knows which ones the model has.
#[test]
fn an_open_list_of_levels_loses_those_the_model_has_not() {
    use serde_json::json;
    let mut app = App::new(blinkcode_tui::Options::default());
    app.event(says(json!({"type": "model_changed", "model": "zai/glm-5.4"})));
    app.event(says(json!({"type": "effort_changed", "effort": "high"})));
    typed(&mut app, "/effort ");
    assert!(shown(&mut app, 120, 36).contains("minimal"));
    app.set_models(many_models(), false);
    let screen = shown(&mut app, 120, 36);
    assert!(screen.marks("high") && !screen.contains("minimal"), "{screen}");
}

/// F19: both lists have the same levels under the same names, and say which one is on.
#[test]
fn the_levels_have_one_set_of_names() {
    use serde_json::json;
    let in_use = |list: &str, effort: Option<&str>| {
        let mut app = App::new(blinkcode_tui::Options::default());
        app.event(says(json!({"type": "model_changed", "model": "zai/glm-5.4"})));
        if let Some(effort) = effort {
            app.event(says(json!({"type": "effort_changed", "effort": effort})));
        }
        app.set_models(many_models(), false);
        typed(&mut app, list);
        shown(&mut app, 120, 36)
    };
    let screen = in_use("/effort ", Some("high"));
    assert!(screen.marks("high") && screen.contains("in use"), "{screen}");
    assert!(
        !screen.contains("minimal") && !screen.contains("medium"),
        "this model has no such level: {screen}"
    );
    let screen = in_use("/effort ", None);
    assert!(screen.marks("default") && screen.contains("in use"), "Enter changes nothing: {screen}");
    let screen = in_use("/model ", Some("off"));
    assert!(screen.contains("Thinking   off  low  high  max") && !screen.contains("default"), "{screen}");
    assert!(in_use("/model ", None).contains("Thinking   default  off  low  high  max"));
}

#[test]
fn agents_side_by_side() {
    use blinkcode_tui::{Code, Input, Key};
    let open = |app: &mut App| app.input(Input::Key(Key { ctrl: true, ..Key::new(Code::Char('t')) }));
    insta::assert_snapshot!(screen_after("side", (120, 36), open));
    let second = |app: &mut App| {
        open(app);
        app.draw(&mut Screen::new(120, 36));
        app.input(Input::Key(Key::new(Code::Right)));
    };
    let text = screen_after("side", (120, 36), second);
    assert!(text.contains("2   Check the prices   src/prices.ts"), "{text}");
    // A letter looks for one, and in a narrow window they are a list as well.
    let typed = |app: &mut App| {
        open(app);
        app.input(Input::Key(Key::new(Code::Char('m'))));
    };
    assert!(!screen_after("side", (120, 36), typed).contains("ctrl+x stop this agent"));
    assert!(screen_after("side", (60, 24), open).contains("3 agents   2 working   1 done"));
    let opened = |app: &mut App| {
        open(app);
        app.draw(&mut Screen::new(120, 36));
        app.input(Input::Key(Key::new(Code::Char('3'))));
    };
    assert!(screen_after("side", (120, 36), opened).contains("Message Check the opening hours"));
}

/// Every model is in the one list, and ten keys go through all of it.
#[test]
fn all_models_are_in_one_list() {
    use blinkcode_tui::{Code, Effect, Input, Key};
    let open = |size: (usize, usize)| {
        let mut app = App::new(blinkcode_tui::Options::default());
        app.input(Input::Focus(true));
        app.set_models(models_of_makers(), false);
        typed(&mut app, "/model ");
        let screen = shown(&mut app, size.0, size.1);
        (app, screen)
    };
    for size in [(120, 36), (80, 24), (50, 24)] {
        let (mut app, screen) = open(size);
        assert!(screen.contains("361 models from 41 makers") && !screen.contains("Type to find"), "{screen}");
        // Right goes to the next head, and that stands over its models wherever they are.
        let mut heads = Vec::new();
        for _ in 0..60 {
            let screen = shown(&mut app, size.0, size.1);
            let head = screen.lines().skip_while(|row| !row.contains("Input")).nth(1).unwrap_or_default();
            heads.push(
                head.split("  ").find(|part| !part.trim().is_empty()).unwrap_or_default().trim().to_owned(),
            );
            press(&mut app, Code::Right);
        }
        heads.dedup();
        assert!(
            heads.starts_with(&["Used lately", "Recommended", "Anthropic", "OpenAI"].map(str::to_owned)),
            "{heads:?}"
        );
        assert!(heads.len() > 30, "{size:?} {heads:?}");
        // Left goes back to the first one of this maker, and then to the one before.
        press(&mut app, Code::Home);
        (0..2).for_each(|_| press(&mut app, Code::Right));
        press(&mut app, Code::Down);
        let marks = |app: &mut App, name: &str| {
            let screen = shown(app, size.0, size.1);
            assert!(screen.marks(name), "{size:?} {name}\n{screen}");
        };
        press(&mut app, Code::Left);
        marks(&mut app, "Claude Opus 4.8");
        press(&mut app, Code::End);
        marks(&mut app, "+6 older");
        // Enter opens what is folded, and takes nothing.
        press(&mut app, Code::Enter);
        marks(&mut app, "Other 344");
        assert!(app.take_commands().is_empty());
        press(&mut app, Code::End);
        marks(&mut app, "Other 349");
        press(&mut app, Code::PageUp);
        assert!(!shown(&mut app, size.0, size.1).contains("Other 349 "));
        // Typing finds what is folded, too, under its maker.
        typed(&mut app, "opus 5.5");
        let screen = shown(&mut app, size.0, size.1);
        assert!(screen.contains("Anthropic") && screen.marks("Claude Opus 5.5"), "{screen}");
        assert!(screen.contains("1 found"), "{screen}");
    }
    // From the recommended ones the next press shows one that doesn't stand there already.
    let mut app = App::new(blinkcode_tui::Options::default());
    let mut models = models_of_makers();
    models.iter_mut().filter_map(|choice| choice.model.as_mut()).for_each(|model| model.is_older = false);
    app.set_models(models, false);
    typed(&mut app, "/model ");
    shown(&mut app, 120, 36);
    (0..2).for_each(|_| press(&mut app, Code::Right));
    let screen = shown(&mut app, 120, 36);
    assert!(screen.marks("Claude Opus 5.5"), "{screen}");
    // One key marks a favorite, and it stands on top from then on, also under its maker.
    let (mut app, _) = open((120, 36));
    (0..2).for_each(|_| press(&mut app, Code::Right));
    press(&mut app, Code::Down);
    app.input(Input::Key(Key { ctrl: true, ..Key::new(Code::Char('f')) }));
    let kept = Effect::Favorite { model: "anthropic/claude-opus-5.6".into(), is_on: true };
    assert!(app.take_effects().contains(&kept));
    press(&mut app, Code::Home);
    let screen = shown(&mut app, 120, 36);
    assert!(screen.contains("Favorites") && screen.marks("Claude Opus 5.6"), "{screen}");
    assert_eq!(screen.matches("Claude Opus 5.6").count(), 2, "{screen}");
    press(&mut app, Code::Enter);
    let asked = blinkcode_protocol::Command::SetModel { model: "anthropic/claude-opus-5.6".into() };
    assert!(app.take_commands().contains(&asked));
}

/// The row that Enter takes can be seen, whatever the height of the window is.
#[test]
fn the_marked_model_is_in_sight_in_every_window() {
    use blinkcode_tui::Code;
    let mut pages = 0;
    for height in 18..=44 {
        let mut app = App::new(blinkcode_tui::Options::default());
        app.set_models(models_of_makers(), false);
        typed(&mut app, "/model ");
        shown(&mut app, 100, height);
        press(&mut app, Code::End);
        let screen = shown(&mut app, 100, height);
        if !screen.contains("Choose a model") {
            // So low that the list stands at the prompt.
            continue;
        }
        pages += 1;
        assert!(screen.marks("+6 older"), "{height} rows:\n{screen}");
        for _ in 0..12 {
            press(&mut app, Code::Up);
            let screen = shown(&mut app, 100, height);
            let marked = screen.lines().filter(|row| row.trim_start().starts_with('›')).count();
            // The field to write in, and the marked one.
            assert_eq!(marked, 2, "{height} rows:\n{screen}");
        }
    }
    assert!(pages > 20, "{pages}");
}

/// The wheel goes through the list, and no amount below it is cut in the middle.
#[test]
fn the_wheel_goes_through_the_models() {
    use blinkcode_tui::{Input, Mouse, MouseKind};
    let mut app = App::new(blinkcode_tui::Options::default());
    app.set_models(models_of_makers(), false);
    typed(&mut app, "/model ");
    let first = shown(&mut app, 80, 24);
    for _ in 0..9 {
        app.input(Input::Mouse(Mouse { kind: MouseKind::WheelDown, col: 20, row: 10 }));
    }
    let after = shown(&mut app, 80, 24);
    assert!(first.contains("Used lately") && !after.contains("Used lately"), "{after}");
}

/// A faster way to a model is no row of its own: one key puts it in the place of the usual one, with what it costs.
#[test]
fn a_model_that_goes_faster_has_one_row() {
    use blinkcode_tui::{Code, Input, Key};
    let models = || {
        let mut all = models_of_makers();
        let at = all.iter().position(|choice| choice.value == "openai/gpt-6.3-astra").unwrap();
        let mut fast = all[at].clone();
        fast.value = "openai/gpt-6.3-astra-fast".into();
        let model = fast.model.as_mut().unwrap();
        (model.id, model.name) = (fast.value.clone(), "GPT-6.3 Astra (Fast)".into());
        (model.faster_than, model.good_for) = ("openai/gpt-6.3-astra".into(), String::new());
        model.price = Some(blinkcode_tui::Price { read: 16.0, cached: 1.6, written: 80.0 });
        all.insert(at + 1, fast);
        all
    };
    let ctrl_s = Input::Key(Key { ctrl: true, ..Key::new(Code::Char('s')) });
    for size in [(120, 36), (80, 24)] {
        let mut app = App::new(blinkcode_tui::Options::default());
        app.set_models(models(), false);
        typed(&mut app, "/model astra");
        let screen = shown(&mut app, size.0, size.1);
        assert!(screen.marks("GPT-6.3 Astra") && screen.contains("1 found"), "{screen}");
        assert!(screen.contains("ctrl+s fast: 2x the price") && !screen.contains("(Fast)"), "{screen}");
        app.input(ctrl_s.clone());
        let screen = shown(&mut app, size.0, size.1);
        assert!(screen.marks("GPT-6.3 Astra (Fast)") && screen.contains("$16.0"), "{screen}");
        assert!(screen.contains("ctrl+s as usual") && screen.contains("1 found"), "{screen}");
        press(&mut app, Code::Enter);
        let asked = blinkcode_protocol::Command::SetModel { model: "openai/gpt-6.3-astra-fast".into() };
        assert_eq!(app.take_commands(), [asked]);
    }
    // While it is in use, that is what its row says, in each group.
    let options = blinkcode_tui::Options { model: "openai/gpt-6.3-astra-fast".into(), ..Default::default() };
    let mut app = App::new(options);
    app.set_models(models(), false);
    typed(&mut app, "/model ");
    let screen = shown(&mut app, 120, 50);
    assert!(screen.marks("GPT-6.3 Astra (Fast)  in use"), "{screen}");
    assert_eq!(screen.matches("GPT-6.3 Astra (Fast)").count(), screen.matches("GPT-6.3 Astra").count());
    // Who looks for the fast one finds it by that word.
    typed(&mut app, "astra fast");
    assert!(shown(&mut app, 120, 50).contains("1 found"));
}
