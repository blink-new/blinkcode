//! `/context`: the window as a map, what is in each part of it, and the ways there.

mod support;

use blinkcode_protocol::Command;
use blinkcode_testkit::look::Marks as _;
use blinkcode_tui::{App, Choice, Code, Depth, Input, Model, Mouse, MouseKind, Options, Server, ServerState};
use serde_json::json;
use support::*;

fn run(person: &mut Person, command: &str) -> String {
    person.types(command);
    person.press(Code::Enter)
}

/// A click in the middle of these words.
fn click(person: &mut Person, words: &str) -> String {
    let screen = person.screen();
    let found = screen.lines().enumerate().find_map(|(row, line)| {
        let from = line[..line.find(words)?].chars().count();
        Some((from + words.chars().count() / 2, row))
    });
    let Some((col, row)) = found else { panic!("{words:?} is not on\n{screen}") };
    click_at(person, col, row)
}

fn click_at(person: &mut Person, col: usize, row: usize) -> String {
    for kind in [MouseKind::Press, MouseKind::Release] {
        person.app.input(Input::Mouse(Mouse { kind, col, row }));
    }
    person.screen()
}

/// The provider has counted so much of 200k.
fn counts(person: &mut Person, tokens: u64) {
    person.sees(
        None,
        json!({"type": "usage_updated", "model": "m", "usage": {"input": tokens, "output": 0, "cache_read": 0, "cache_write": 0, "reasoning": 0}, "context_window": 200_000}),
    );
}

/// What the agent says of a conversation that is well under way.
fn filling() -> serde_json::Value {
    let part = |kind: &str, name: &str, tokens: u64| json!({"kind": kind, "name": name, "tokens": tokens});
    let mut parts = [
        part("result", "Read ~/code/orders/src/checkout/discounts.rs", 24_100),
        part("result", "Bash cargo test --workspace --no-fail-fast -- --nocapture", 17_300),
        part("instructions", "~/code/orders/AGENTS.md", 12_000),
        part("answers", "", 8_200),
        part("server", "mcp|github", 6_400),
        part("result", "git log --oneline", 2_100),
        part("program", "", 1_900),
        part("prompts", "", 1_300),
        part("result", "mcp__github__issues", 900),
        part("tool", "Read", 700),
        part("tool", "Bash", 600),
        part("skills", "", 500),
        part("pictures", "", 100),
    ];
    parts[0]["count"] = 3.into();
    parts[4]["count"] = 41.into();
    parts[4]["is_unused"] = true.into();
    parts[11]["count"] = 84.into();
    let used: u64 = parts.iter().map(|part| part["tokens"].as_u64().unwrap_or_default()).sum();
    json!({"type": "context", "report": {
    "model": "m", "window": 200_000, "summary_at": 168_000, "used": used, "parts": parts, "advice": []}})
}

/// A session that knows the whole path, while names from the home begin with `~`.
fn in_orders() -> Person {
    let mut person = Person::new();
    person.app = App::new(Options { folder: "~/code/orders".into(), still: true, ..Options::default() });
    person.sees(
        None,
        json!({"type": "session_started", "session_id": "s", "cwd": "/home/me/code/orders", "model": "deepseek/deepseek-v4",
        "permission_mode": "default", "version": "1"}),
    );
    person
}

/// F-0225, F-0208: the window as a map with what each color is, what is in the marked part, and what to do about it.
#[test]
fn the_context_is_a_map() {
    let mut person = in_orders();
    person.size = (120, 40);
    // All of it stands in its place before the agent has looked.
    let page = run(&mut person, "/context");
    assert!(page.contains("MCP servers") && page.contains("esc back"), "{page}");
    assert_eq!(person.sent(), [Command::Context]);
    person.sees(None, filling());
    insta::assert_snapshot!(person.screen());
    for _ in 0..7 {
        person.press(Code::Down);
    }
    insta::assert_snapshot!("the_tool_results_are_marked", person.screen());
    person.size = (80, 24);
    insta::assert_snapshot!("context_at_80", person.screen());
    person.size = (60, 20);
    insta::assert_snapshot!("context_at_60", person.screen());
    person.app.set_depth(Depth::None);
    insta::assert_snapshot!("context_without_colors", person.screen());
    assert_eq!(person.sent(), []);
}

/// F-0225: Apple's Terminal leaves a line between two rows, which would cut every second large cell in two.
#[test]
fn where_rows_do_not_join_no_cell_goes_over_two() {
    let mut person = in_orders();
    person.size = (120, 40);
    run(&mut person, "/context");
    person.sees(None, filling());
    assert!(person.screen().contains("▀▀ ▀▀"));
    person.app.set_rows_join(false);
    let page = person.screen();
    assert!(!page.contains('▀') && !page.contains('█') && page.contains("▄ ▄ ▄"), "{page}");
    for words in ["Tool results", "44k", "Kept for the summary", "Largest"] {
        assert!(page.contains(words), "{words}: {page}");
    }
}

/// The session knows the one and the model wrote the other, whichever way round.
#[test]
fn a_folder_with_two_names_on_a_mac_is_still_this_one() {
    for folder in ["/private/tmp/shop", "/tmp/shop"] {
        let mut person = Person::new();
        person.size = (120, 40);
        person.sees(
            None,
            json!({"type": "session_started", "session_id": "s", "cwd": folder, "model": "m",
            "permission_mode": "default", "version": "1"}),
        );
        run(&mut person, "/context");
        let mut report = filling();
        report["report"]["parts"][0]["name"] = "Read /tmp/shop/long.txt".into();
        report["report"]["parts"][1]["name"] = "Read /private/tmp/shop/src/a.rs".into();
        person.sees(None, report);
        let page = person.screen();
        assert!(page.contains("Read long.txt") && page.contains("Read src/a.rs"), "{folder}: {page}");
    }
}

/// The agent looks only between two steps. Whoever has gone on until then isn't interrupted.
#[test]
fn a_page_that_was_closed_stays_closed() {
    let mut person = Person::with_agents(0);
    let page = run(&mut person, "/context");
    assert!(page.contains("after this step"), "{page}");
    person.press(Code::Escape);
    person.types("and then");
    person.sees(None, filling());
    let screen = person.screen();
    assert!(screen.marks("and then") && !screen.contains("Context"), "{screen}");
}

/// In every window each kind stands with its number, nothing stands beyond the edge, and from 80 by 24 on all of it is
/// there without scrolling.
#[test]
fn the_context_fits_every_window() {
    let sizes = (1..130).flat_map(|cols| [(cols, 40), (cols, 24)]);
    for (at, (cols, rows)) in sizes.enumerate() {
        {
            let depth = [Depth::True, Depth::Sixteen, Depth::None][at % 3];
            // Letters of two cells and signs of three bytes, in windows where hardly anything fits.
            let mut odd = filling();
            odd["report"]["parts"][0]["name"] = "Read ~/code/orders/模型 “Größe”/三.rs".into();
            let mut person = Person::with_agents(0);
            person.app.set_depth(depth);
            person.size = (cols, rows);
            run(&mut person, "/context");
            person.sees(None, odd);
            let shown = person.screen();
            if cols >= 40 {
                for (name, tokens) in
                    [("Blink Code", "1.9k"), ("Conversation", "9.5k"), ("Tool results", "44k")]
                {
                    let is_it = |row: &&str| row.contains(name) && row.contains(tokens);
                    assert!(shown.lines().any(|row| is_it(&row)), "{cols} by {rows}, {name}: {shown}");
                }
            }
            if cols >= 80 {
                assert!(!shown.contains("more ↓"), "{cols} by {rows}: {shown}");
            }
            for _ in 0..9 {
                person.press(Code::Down);
            }
            person.press(Code::Enter);
            person.press(Code::Escape);
        }
    }
}

/// Before the first word it is our own estimate and says so, and a server that is still starting has no number.
/// Once it runs the agent looks again.
#[test]
fn the_context_before_the_first_word() {
    let mut person = Person::new();
    let server = |state: ServerState| Server { name: "mcp|slow".into(), state, ..Server::default() };
    person.app.set_servers(vec![server(ServerState::Starting)]);
    run(&mut person, "/context");
    assert_eq!(person.sent(), [Command::Context]);
    let mut report = filling();
    report["report"]["is_estimate"] = true.into();
    report["report"]["starting"] = json!(["mcp|slow"]);
    person.sees(None, report.clone());
    insta::assert_snapshot!(person.screen());
    for _ in 0..3 {
        person.press(Code::Down);
    }
    assert!(person.screen().contains("mcp|slow   starting"), "{}", person.screen());
    for cols in 1..130 {
        person.size = (cols, 40);
        person.screen();
    }
    assert_eq!(person.sent(), []);
    person.app.set_servers(vec![server(ServerState::Ready)]);
    assert_eq!(person.sent(), [Command::Context]);
    person.sees(None, filling());
    person.app.set_servers(vec![server(ServerState::Ready)]);
    assert_eq!(person.sent(), [], "nothing is waited for any more");
}

/// The word that a server runs can overtake the report that still waits for it. Then the agent looks once more, and
/// not for ever when it says the same again.
#[test]
fn a_server_that_started_before_the_report_was_there_is_counted() {
    let mut person = Person::new();
    let server = |state: ServerState| Server { name: "quick".into(), state, ..Server::default() };
    person.app.set_servers(vec![server(ServerState::Starting)]);
    run(&mut person, "/context");
    person.app.set_servers(vec![server(ServerState::Ready)]);
    assert_eq!(person.sent(), [Command::Context]);
    let mut report = filling();
    report["report"]["starting"] = json!(["quick"]);
    // Its tools can be counted already, and then it stands on the page once.
    let counted = json!({"kind": "server", "name": "quick", "tokens": 300});
    report["report"]["parts"].as_array_mut().unwrap().push(counted);
    person.sees(None, report.clone());
    for _ in 0..3 {
        person.press(Code::Down);
    }
    let screen = person.screen();
    assert!(screen.contains("300   quick") && !screen.contains("starting"), "{screen}");
    assert_eq!(person.sent(), [Command::Context], "it runs already");
    person.sees(None, report);
    assert_eq!(person.sent(), []);
}

/// How full the window is stands in the corner, and a click on it opens the map, in its long form and in its short ones.
/// `?` names the command.
#[test]
fn the_corner_is_the_way_to_the_map() {
    for (cols, words) in [(120, "39% of context used"), (80, "39% context"), (50, "39% context"), (40, "39%")]
    {
        let mut person = Person::with_agents(0);
        person.turn_ends();
        person.size = (cols, 30);
        counts(&mut person, 76_100);
        person.sent();
        let screen = click(&mut person, words);
        assert_eq!(person.sent(), [Command::Context], "{cols}: {screen}");
        assert!(screen.contains("Conversation"), "{cols}: {screen}");
        assert!(screen.contains(words), "the corner stays: {screen}");
    }
    let mut person = Person::new();
    person.size = (120, 40);
    assert!(person.press(Code::Char('?')).contains("/context"));
}

/// A click on a cell marks what it is made of, and the next one shows all of that. Esc goes the same way back.
#[test]
fn a_click_on_the_map_goes_into_it() {
    let mut person = in_orders();
    person.size = (120, 40);
    run(&mut person, "/context");
    person.sees(None, filling());
    let overview = person.screen();
    let map = overview.lines().position(|row| row.contains("██")).unwrap_or_default();
    // The third row of cells is the one with the tool results.
    let marked = click_at(&mut person, 30, map + 3);
    assert!(marked.lines().any(|row| row.contains("›") && row.contains("Tool results")), "{marked}");
    assert!(!marked.contains("AGENTS.md is long") && marked.contains("Use github issues"), "{marked}");
    // All of them stand there already, so nothing is behind it.
    assert_eq!(click_at(&mut person, 30, map + 3), marked);
    person.press(Code::Down);
    person.press(Code::Down);
    for _ in 0..8 {
        person.press(Code::Up);
    }
    assert_eq!(person.screen(), overview);
    person.waits(2_000);
    person.screen();
    let all = person.press(Code::Enter);
    assert!(all.contains("Everything") && all.contains("100   12") || all.contains("Pictures"), "{all}");
    assert_eq!(person.press(Code::Escape), overview);
    assert!(!person.press(Code::Escape).contains("Everything"));
}

/// While the agent works the map follows it. It is asked once and not again before it has answered, and the kind that
/// is marked stays in its place.
#[test]
fn the_map_fills_while_the_agent_works() {
    let mut person = Person::with_agents(0);
    person.size = (120, 40);
    run(&mut person, "/context");
    assert_eq!(person.sent(), [Command::Context]);
    for words in ["I", " read", " it"] {
        person.sees(None, json!({"type": "text_delta", "text": words}));
    }
    assert_eq!(person.sent(), [], "it was asked already");
    person.sees(None, filling());
    assert_eq!(person.sent(), [], "an answer is no reason to ask");
    for _ in 0..7 {
        person.press(Code::Down);
    }
    let before = person.screen();
    counts(&mut person, 90_000);
    counts(&mut person, 91_000);
    assert_eq!(person.sent(), [Command::Context]);
    let mut more = filling();
    more["report"]["used"] = 96_100.into();
    more["report"]["parts"][0]["tokens"] = 44_100.into();
    person.sees(None, more);
    let after = person.screen();
    let row = |screen: &str, words: &str| screen.lines().position(|row| row.contains(words));
    for words in ["Blink Code  ", "Tool results  ", "Pictures  ", "Free", "Kept for", "esc back"] {
        assert_eq!(row(&before, words), row(&after, words), "{words}: {after}");
    }
    assert!(
        after.lines().any(|row| row.contains("›") && row.contains("Tool results") && row.contains("64k")),
        "{after}"
    );
    assert!(after.contains("96k of 200k used") && after.contains("49% of context used"), "{after}");
}

/// `c` summarizes the conversation and the page stays. Afterwards the agent is asked what is left.
#[test]
fn a_summary_is_one_key_away() {
    let mut person = in_orders();
    person.size = (120, 40);
    run(&mut person, "/context");
    person.sees(None, filling());
    assert!(person.screen().contains("c summarizes now and makes about 47k of room"));
    assert_eq!(person.sent(), [Command::Context]);
    let screen = person.press(Code::Char('c'));
    assert!(person.sent().is_empty() && !screen.contains("c again"), "nobody has read it yet: {screen}");
    person.waits(2_000);
    // A letter that was typed by mistake only says what it is for, and any other key ends that.
    let screen = person.press(Code::Char('c'));
    assert!(screen.contains("c again summarizes the conversation. To undo it later: esc esc"), "{screen}");
    person.press(Code::Down);
    person.waits(2_000);
    person.screen();
    person.press(Code::Char('c'));
    person.waits(20_000);
    assert!(!person.screen().contains("c again"), "it counts for as long as it stands there");
    person.press(Code::Char('c'));
    assert_eq!(person.sent(), []);
    let screen = person.press(Code::Char('c'));
    assert_eq!(person.sent(), [Command::Compact { instructions: None }]);
    assert!(screen.contains("Summarizing the conversation") && !screen.contains("c again"), "{screen}");
    person.press(Code::Char('c'));
    assert_eq!(person.sent(), [], "one is enough");
    person.sees(None, json!({"type": "compacted", "before_tokens": 76_100, "after_tokens": 24_000}));
    assert_eq!(person.sent(), [Command::Context]);
    let mut less = filling();
    less["report"]["parts"] = json!([{"kind": "summary", "name": "", "tokens": 24_000}]);
    less["report"]["used"] = 24_000.into();
    person.sees(None, less);
    let screen = person.screen();
    assert!(screen.contains("24k of 200k used") && !screen.contains("Summarizing"), "{screen}");
}

/// When there is no summary the page says why, and doesn't wait for one.
#[test]
fn a_summary_that_did_not_work_says_so_on_the_page() {
    let failed = json!({"type": "compaction_failed", "reason": "The provider is down"});
    let none = json!({"type": "notice", "text": "There is nothing to summarise yet."});
    for (event, words) in
        [(failed, "No summary. The provider is down"), (none, "No summary. There is nothing")]
    {
        let mut person = in_orders();
        person.size = (120, 40);
        run(&mut person, "/context");
        person.sees(None, filling());
        person.screen();
        person.waits(2_000);
        person.screen();
        person.press(Code::Char('c'));
        let screen = person.press(Code::Char('c'));
        assert!(screen.contains("Summarizing the conversation"), "{screen}");
        person.sees(None, event);
        let screen = person.screen();
        assert!(screen.contains(words) && !screen.contains("Summarizing"), "{screen}");
        // Another try begins without it.
        person.waits(2_000);
        person.screen();
        person.press(Code::Char('c'));
        let screen = person.press(Code::Char('c'));
        assert!(
            screen.contains("Summarizing the conversation") && !screen.contains("No summary"),
            "{screen}"
        );
    }
}

/// The share of the page and the one in the corner.
fn both_shares(screen: &str) -> (String, String) {
    let before = |row: &str| {
        let from = row[..row.rfind('%').unwrap_or_default()].rfind(' ').map_or(0, |at| at + 1);
        row[from..].split('%').next().unwrap_or_default().to_owned()
    };
    let row = |words: &str| screen.lines().find(|row| row.contains(words)).map(before).unwrap_or_default();
    (row(" used   "), row("of context used"))
}

/// The corner says the same as the page after a summary,
#[test]
fn after_a_summary_the_corner_says_what_the_page_says() {
    let mut person = Person::with_agents(0);
    person.turn_ends();
    person.size = (120, 40);
    counts(&mut person, 76_100);
    run(&mut person, "/context");
    person.sees(None, filling());
    assert_eq!(both_shares(&person.screen()), ("39".into(), "39".into()));
    person.sees(None, json!({"type": "compacted", "before_tokens": 76_100, "after_tokens": 24_000}));
    let mut less = filling();
    less["report"]["parts"] = json!([{"kind": "summary", "name": "", "tokens": 25_000}]);
    less["report"]["used"] = 25_000.into();
    person.sees(None, less);
    assert_eq!(both_shares(&person.screen()), ("13".into(), "13".into()));
    let screen = person.press(Code::Escape);
    assert!(screen.contains("13% of context used"), "{screen}");
}

/// after the change to a model that reads less at once, also before that one has answered,
#[test]
fn after_another_model_was_chosen_the_corner_counts_with_its_window() {
    let model = |id: &str, window: u64| Choice {
        value: id.into(),
        model: Some(Model { id: id.into(), name: id.into(), window: Some(window), ..Model::default() }),
        ..Choice::default()
    };
    let mut person = Person::with_agents(0);
    person.turn_ends();
    person.size = (120, 40);
    person.app.set_models(vec![model("m", 200_000), model("small", 100_000)], false);
    counts(&mut person, 76_100);
    assert!(person.screen().contains("39% of context used"), "{}", person.screen());
    person.sees(None, json!({"type": "model_changed", "model": "small"}));
    assert!(person.screen().contains("77% of context used"), "{}", person.screen());
    run(&mut person, "/context");
    let mut report = filling();
    report["report"]["window"] = 100_000.into();
    report["report"]["summary_at"] = 84_000.into();
    report["report"]["model"] = "small".into();
    person.sees(None, report);
    assert_eq!(both_shares(&person.screen()), ("77".into(), "77".into()));
    // The list can come after the conversation that goes on.
    let mut person = Person::with_agents(0);
    person.turn_ends();
    person.size = (120, 40);
    counts(&mut person, 76_100);
    person.sees(None, json!({"type": "model_changed", "model": "small"}));
    person.app.set_models(vec![model("small", 100_000)], false);
    assert!(person.screen().contains("77% of context used"), "{}", person.screen());
}

/// and in the view of an agent it is about that one's own window. The map is about the main conversation, so nothing
/// leads to it from there.
#[test]
fn in_the_view_of_an_agent_the_corner_is_about_its_own_window() {
    let mut person = Person::with_agents(1);
    person.size = (120, 40);
    counts(&mut person, 76_100);
    person.sees(
        Some("a1"),
        json!({"type": "usage_updated", "model": "m", "context_window": 100_000,
        "usage": {"input": 9_000, "output": 0, "cache_read": 0, "cache_write": 0, "reasoning": 0}}),
    );
    person.ctrl('t');
    person.press(Code::Enter);
    assert!(person.screen().contains("9% of context used"), "{}", person.screen());
    person.sent();
    let screen = click(&mut person, "9% of context used");
    assert!(!screen.contains("MCP servers") && person.sent().is_empty(), "{screen}");
    let screen = run(&mut person, "/context");
    assert!(screen.contains("Use /context in the main conversation"), "{screen}");
}
