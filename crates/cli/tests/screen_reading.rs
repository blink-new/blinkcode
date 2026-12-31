//! Following the work of the real program, and steering it.

#![allow(clippy::unwrap_used, reason = "a test that can't start its program should fail")]

mod support;

use std::time::Duration;

use blinkcode_testkit::{Key, Reply, Terminal};
use serde_json::json;
use support::{person::*, *};

fn ready(stage: &Stage, more: &[(&str, &str)]) -> Terminal {
    let terminal = open(stage, person::ASKS, more);
    terminal.wait_for("Model    model").unwrap();
    terminal
}

fn raw(terminal: &Terminal) -> String {
    String::from_utf8_lossy(&terminal.raw_output()).into_owned()
}

fn wait_for_the_end(terminal: &Terminal) {
    terminal.wait_until("the turn to end", |screen| !screen.contains("esc to stop")).unwrap();
}

/// F-0606: with wide characters, narrow and wide, and nothing above moves while it is written.
#[tokio::test(flavor = "multi_thread")]
async fn a_table_lines_up_while_it_is_written() {
    let answer = "## Prices\n\n| Item | 価格 | Note |\n|---|---:|---|\n| 緑茶 | 120 | hot |\n| Coffee | 3 | *cold* |\n\n\
                  ```rust\nlet a = 1;\n```\n\nThat is `all`.";
    for (rows, cols) in [(40, 40), (40, 200)] {
        let stage = Stage::new([Reply::text(answer).with_pause(Duration::from_millis(5))]).await;
        let terminal = ready(&stage, &[]);
        terminal.resize(rows, cols).unwrap();
        say(&terminal, "prices?");
        terminal.wait_for("Prices").unwrap();
        terminal.wait_for("That is all.").unwrap();
        wait_for_the_end(&terminal);
        let screen = terminal.screen();
        assert!(!screen.contains("##") && !screen.contains("```") && !screen.contains("|---"), "{screen}");
        // A wide character takes two columns, so the last column begins at one place.
        let column = |word: &str| {
            let line = screen.lines().find(|line| line.contains(word)).unwrap();
            let before = &line[..line.find(word).unwrap()];
            before.chars().map(|letter| if letter as u32 > 0x2e80 { 2 } else { 1 }).sum::<usize>()
        };
        assert_eq!(column("hot"), column("cold"), "at {cols} columns\n{screen}");
        assert_eq!(column("hot"), column("Note"), "at {cols} columns\n{screen}");
    }
}

/// F-0609: folded, then whole.
#[tokio::test(flavor = "multi_thread")]
async fn a_folded_result_opens_and_is_complete() {
    let stage = Stage::new([]).await;
    let text: String = (1..=60).map(|line| format!("row {line} of the file\n")).collect();
    let path = stage.write("long.txt", &text);
    stage.model.push(Reply::tool_calls(&[("c1", "Read", json!({"file_path": path}))]));
    stage.model.push(Reply::text("I read it."));
    let terminal = ready(&stage, &[]);
    terminal.resize(90, 100).unwrap();
    say(&terminal, "read it");
    let screen = terminal.wait_for("I read it.").unwrap();
    assert!(!screen.contains("row 30 of the file"), "folded\n{screen}");
    terminal.press(Key::Ctrl('o')).unwrap();
    terminal.wait_for("▸").unwrap();
    // The answer comes after it, and what the program says about the turn.
    for _ in 0..5 {
        if terminal.screen().contains("▸ Read") {
            break;
        }
        terminal.press(Key::Up).unwrap();
        std::thread::sleep(Duration::from_millis(100));
    }
    terminal.wait_for("▸ Read").unwrap();
    terminal.press(Key::Enter).unwrap();
    let screen = terminal.wait_for("row 60 of the file").unwrap();
    assert!((1..=60).all(|line| screen.contains(&format!("row {line} of the file"))), "{screen}");
}

/// F-0611: a word of the first turn, with the output that is folded.
#[tokio::test(flavor = "multi_thread")]
async fn a_word_of_the_first_turn_is_found() {
    let stage = Stage::new([Reply::text("The needle lies in the barn.")]).await;
    for turn in 0..12 {
        stage.model.push(Reply::text(&format!("Answer {turn}.\n\n{}", "filler\n\n".repeat(8))));
    }
    let terminal = ready(&stage, &[]);
    say(&terminal, "where?");
    terminal.wait_for("The needle").unwrap();
    wait_for_the_end(&terminal);
    for turn in 0..12 {
        say(&terminal, "more");
        terminal.wait_for(&format!("Answer {turn}.")).unwrap();
        wait_for_the_end(&terminal);
    }
    assert!(!terminal.screen().contains("needle"));
    terminal.press(Key::Ctrl('o')).unwrap();
    terminal.type_text("/barn").unwrap();
    terminal.wait_for("The needle lies in the barn.").unwrap();
}

/// F-0612: as it was written, and through the terminal itself, which is how it works over SSH.
#[tokio::test(flavor = "multi_thread")]
#[cfg(unix)]
async fn an_answer_is_copied_as_markdown() {
    let long = "A sentence that is so long that it goes over the end of the row. ".repeat(3);
    let answer = format!("**Bold**\n\n{long}\n\n- one\n- two");
    let stage = Stage::new([Reply::text(&answer)]).await;
    let terminal = ready(&stage, &[("SSH_CONNECTION", "1 2 3 4"), ("SSH_TTY", "/dev/pts/1")]);
    say(&terminal, "go");
    terminal.wait_for("two").unwrap();
    wait_for_the_end(&terminal);
    terminal.type_text("/copy").unwrap();
    terminal.wait_for("› /copy").unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_until("the clipboard", |_| raw(&terminal).contains("\x1b]52;c;")).unwrap();
    let raw = raw(&terminal);
    let code = &raw[raw.find("\x1b]52;c;").unwrap() + 7..];
    let code = &code[..code.find(['\x07', '\x1b']).unwrap()];
    assert_eq!(decoded(code).trim_end(), answer.trim_end());
}

fn decoded(base64: &str) -> String {
    const LETTERS: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let bits: String = base64
        .chars()
        .filter_map(|letter| LETTERS.find(letter))
        .map(|value| format!("{value:06b}"))
        .collect();
    let bytes: Vec<u8> =
        (0..bits.len() / 8).map(|at| u8::from_str_radix(&bits[at * 8..at * 8 + 8], 2).unwrap()).collect();
    String::from_utf8(bytes).unwrap()
}

/// F-0622
#[tokio::test(flavor = "multi_thread")]
async fn characters_nobody_can_see_are_shown() {
    let stage = Stage::new([Reply::text("pay\u{200b}pal and \u{202e}evil")]).await;
    let terminal = ready(&stage, &[]);
    say(&terminal, "go");
    let screen = terminal.wait_for("evil").unwrap().to_lowercase();
    let line = screen.lines().find(|line| line.contains("evil")).unwrap();
    assert!(line.contains("200b") && line.contains("202e"), "{line:?}");
}

/// F-0625
#[tokio::test(flavor = "multi_thread")]
async fn a_tiny_window_and_a_hundred_sizes() {
    let stage = Stage::new([]).await;
    let path = stage.write("a.txt", "one\n");
    let edit = json!({"file_path": path, "old_string": "one", "new_string": "two"});
    stage.model.push(Reply::tool_calls(&[("c1", "Read", json!({"file_path": path}))]));
    stage.model.push(Reply::tool_calls(&[("c2", "Edit", edit)]));
    stage.model.push(Reply::text("The number is 42."));
    let terminal = ready(&stage, &[]);
    for size in 0..100u16 {
        terminal.resize(10 + size % 37, 20 + size * 2 % 150).unwrap();
        std::thread::sleep(Duration::from_millis(5));
    }
    terminal.resize(24, 20).unwrap();
    terminal
        .wait_until("the small screen", |screen| screen.lines().all(|line| line.chars().count() <= 20))
        .unwrap();
    terminal.type_text("go").unwrap();
    terminal.wait_for("› go").unwrap();
    terminal.press(Key::Enter).unwrap();
    // What must be read before a yes: the file, both sides of the change, and each choice.
    for part in ["a.txt", "one", "two", "Yes", "No"] {
        terminal.wait_for(part).unwrap();
    }
    terminal.wait_until("the mark", |screen| screen.contains("› 1")).unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("42").unwrap();
    assert_eq!(stage.read("a.txt"), "two\n");
}

/// F-0645
#[tokio::test(flavor = "multi_thread")]
async fn without_colors_every_state_has_its_word() {
    let stage = Stage::new([]).await;
    let path = stage.write("a.txt", "one\n");
    let edit = json!({"file_path": path, "old_string": "one", "new_string": "two"});
    stage.model.push(Reply::tool_calls(&[
        ("c1", "Read", json!({"file_path": path})),
        ("c2", "Read", json!({"file_path": stage.project.path().join("missing.txt")})),
    ]));
    stage.model.push(Reply::tool_calls(&[("c3", "Edit", edit)]));
    stage.model.push(Reply::text("Done."));
    let terminal = ready(&stage, &[("NO_COLOR", "1")]);
    say(&terminal, "go");
    terminal.wait_for("+ two").unwrap();
    terminal.wait_for("− one").unwrap();
    let screen = terminal.wait_until("the marked row", |screen| screen.contains("› 1  Yes")).unwrap();
    assert!(screen.contains("failed"), "{screen}");
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("Done.").unwrap();
    let raw = raw(&terminal);
    for code in ["\x1b[3", ";3", ";4"] {
        for color in 0..8 {
            assert!(!raw.contains(&format!("{code}{color}m")), "{code}{color}m");
        }
    }
    assert!(!raw.contains(";38;") && !raw.contains(";48;"));
}

/// F-0653
#[tokio::test(flavor = "multi_thread")]
#[cfg(unix)]
async fn the_title_says_when_it_needs_you() {
    let stage = Stage::new([]).await;
    let path = stage.write("a.txt", "one\n");
    let edit = json!({"file_path": path, "old_string": "one", "new_string": "two"});
    stage.model.push(Reply::tool_calls(&[("c1", "Read", json!({"file_path": path}))]));
    stage.model.push(Reply::tool_calls(&[("c2", "Edit", edit)]));
    stage.model.push(Reply::text("Done."));
    let terminal = ready(&stage, &[]);
    say(&terminal, "go");
    terminal.wait_until("the title", |_| raw(&terminal).contains("\x1b]2;needs you: ")).unwrap();
    terminal.wait_until("the mark", |screen| screen.contains("› 1  Yes")).unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("Done.").unwrap();
    wait_for_the_end(&terminal);
    let seen = raw(&terminal);
    let last = &seen[seen.rfind("\x1b]2;").unwrap()..];
    assert!(!last.starts_with("\x1b]2;needs you") && !last.starts_with("\x1b]2;working"), "{last:?}");
    // It was put aside at the start, and comes back at the end.
    assert!(seen.contains("\x1b[22;2t") || seen.contains("\x1b[22;0t") || seen.contains("\x1b[22t"));
    terminal.press(Key::Ctrl('d')).unwrap();
    terminal.wait_for("again leaves").unwrap();
    terminal.press(Key::Ctrl('d')).unwrap();
    terminal
        .wait_until("the old title", |_| {
            ["\x1b[23;2t", "\x1b[23;0t", "\x1b[23t"].iter().any(|code| raw(&terminal).contains(code))
        })
        .unwrap();
}

/// F-0660: with motion off, nothing is written while nothing happens, also during a turn.
#[tokio::test(flavor = "multi_thread")]
async fn without_motion_nothing_moves() {
    let slow = Reply::text("word after word").with_pause(Duration::from_secs(4));
    let stage = Stage::new([slow]).await;
    let terminal = open(&stage, &["--no-motion"], &[]);
    terminal.wait_for("Model    model").unwrap();
    std::thread::sleep(Duration::from_millis(300));
    let still = terminal.raw_output().len();
    std::thread::sleep(Duration::from_millis(1_500));
    assert_eq!(terminal.raw_output().len(), still);
}

/// F-0658
#[tokio::test(flavor = "multi_thread")]
#[cfg(unix)]
async fn foreign_text_goes_away_with_ctrl_l() {
    let stage = Stage::new([]).await;
    let terminal = ready(&stage, &[]);
    terminal.type_text("my draft").unwrap();
    terminal.wait_for("› my draft").unwrap();
    let before = terminal.raw_output().len();
    terminal.press(Key::Ctrl('l')).unwrap();
    terminal
        .wait_until("a whole new frame", |screen| {
            let raw = terminal.raw_output();
            let new = String::from_utf8_lossy(&raw[before..]).into_owned();
            new.contains("\x1b[2J") && new.contains("my") && screen.contains("› my draft")
        })
        .unwrap();
}

/// F-0358, F-0362, F-0216: chosen in the session; the next request has them, and the
/// conversation stays.
#[tokio::test(flavor = "multi_thread")]
async fn model_and_effort_change_and_the_conversation_stays() {
    let stage = Stage::new([Reply::text("One."), Reply::text("Two."), Reply::text("Three.")]).await;
    let terminal = ready(&stage, &[]);
    say(&terminal, "first");
    terminal.wait_for("One.").unwrap();
    wait_for_the_end(&terminal);
    terminal.type_text("/effort high").unwrap();
    terminal.wait_for("› /effort high").unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("model high").unwrap();
    say(&terminal, "second");
    terminal.wait_for("Two.").unwrap();
    wait_for_the_end(&terminal);
    let effort = |request: &serde_json::Value| request["reasoning"]["effort"].clone();
    let asked = stage.asked();
    assert!(effort(&asked[0]) != "high" && effort(&asked[1]) == "high", "{asked:?}");
    terminal.type_text("/model test/other").unwrap();
    terminal.wait_for("› /model test/other").unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("Asks first   other").unwrap();
    say(&terminal, "third");
    terminal.wait_for("Three.").unwrap();
    let request = stage.asked().last().unwrap().clone();
    assert_eq!(request["model"], "test/other");
    let text = request.to_string();
    assert!(text.contains("first") && text.contains("One.") && text.contains("Two."), "{text}");
}

/// F-0200, F-0201: while it works, Enter adds to the work and Tab waits for its end.
#[tokio::test(flavor = "multi_thread")]
async fn a_message_reaches_the_work_and_another_waits() {
    let stage = Stage::new([]).await;
    let path = stage.write("a.txt", "one\n");
    let slow = Reply::tool_calls(&[("c1", "Read", json!({"file_path": path}))]);
    stage.model.push(slow.with_pause(Duration::from_millis(400)));
    stage.model.push(Reply::text("Both done.").with_pause(Duration::from_millis(300)));
    stage.model.push(Reply::text("And the third."));
    let terminal = ready(&stage, &[]);
    say(&terminal, "first");
    terminal.wait_for("esc to stop").unwrap();
    terminal.type_text("third").unwrap();
    terminal.wait_for("› third").unwrap();
    terminal.press(Key::Tab).unwrap();
    terminal.wait_for("up takes it back").unwrap();
    say(&terminal, "second");
    terminal.wait_for("Both done.").unwrap();
    terminal.wait_for("And the third.").unwrap();
    let asked = stage.asked();
    assert_eq!(asked.len(), 3);
    let texts: Vec<_> = asked
        .iter()
        .map(|request| {
            request["messages"].as_array().unwrap()[1..].iter().map(ToString::to_string).collect::<String>()
        })
        .collect();
    assert!(texts[1].contains("second") && !texts[1].contains("third"), "{texts:#?}");
    assert_eq!(last_text(&asked[2]), "third");
}

/// F-0642: also while an answer is on its way.
#[tokio::test(flavor = "multi_thread")]
async fn the_status_says_what_holds_and_where_it_is_set() {
    let slow = Reply::text(&"word ".repeat(200)).with_pause(Duration::from_millis(100));
    let stage = Stage::new([slow]).await;
    let settings =
        json!({"effort": "low", "permissions": {"allow": ["Bash(make *)"], "deny": ["Read(.env)"]}});
    let folder = stage.home.path().join("blinkcode");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("settings.json"), settings.to_string()).unwrap();
    let terminal = ready(&stage, &[]);
    terminal.resize(60, 160).unwrap();
    say(&terminal, "go");
    terminal.wait_for("word word").unwrap();
    terminal.type_text("/status").unwrap();
    terminal.wait_for("› /status").unwrap();
    terminal.press(Key::Enter).unwrap();
    let parts = [
        env!("CARGO_PKG_VERSION"),
        "test/model",
        "low",
        "Asksfirst",
        "BLINK_API_KEY",
        "1allow,1deny",
        "settings.json:",
        "Thinkingsetin",
    ];
    // It opens at once, and what has to be read from files comes a moment later.
    let is_whole = |screen: &str| {
        // A long path goes over several rows, in the middle of a word.
        let joined: String = screen.split_whitespace().collect();
        parts.iter().all(|part| joined.contains(part))
    };
    let screen = terminal.wait_until(&format!("all of {parts:?}"), is_whole).unwrap();
    assert!(screen.contains("esc to stop"), "the answer goes on\n{screen}");
}

/// F-0402: a proxy without its password, and certificates. What can't be used says why.
#[tokio::test(flavor = "multi_thread")]
async fn the_status_has_the_proxy_and_the_certificates() {
    let stage = Stage::new([]).await;
    let odd = stage.write("odd.pem", "nothing\n");
    let env = [
        ("HTTPS_PROXY", "http://me:hunter2@proxy.example:3128"),
        ("NO_PROXY", "127.0.0.1,.corp.example"),
        ("NODE_EXTRA_CA_CERTS", odd.to_str().unwrap()),
        ("BLINKCODE_CLIENT_CERT", "/not/there.pem"),
    ];
    let terminal = ready(&stage, &env);
    terminal.resize(60, 160).unwrap();
    say(&terminal, "/status");
    terminal.wait_for("This session").unwrap();
    let screen = terminal.screen();
    let joined: String = screen.split_whitespace().collect();
    for part in [
        "Proxyhttp://proxy.example:3128,butnotfor127.0.0.1,.corp.example",
        "Certificatescan'tbeused.",
        "odd.pemholdsnocertificatewecanread.",
        "Owncertificatecan'tbeused.",
        "/not/there.pem",
    ] {
        assert!(joined.contains(part), "{part} is missing\n{screen}");
    }
    assert!(!joined.contains("hunter2"), "{screen}");
}

/// F-0441: what would change, with its place in the file, and one yes for the whole session.
#[tokio::test(flavor = "multi_thread")]
async fn one_yes_covers_the_edits_of_the_session() {
    let stage = Stage::new([]).await;
    let path = stage.write("a.txt", "one\ntwo\nthree\nfour\n");
    let edit = |id, old, new| {
        Reply::tool_calls(&[(id, "Edit", json!({"file_path": path, "old_string": old, "new_string": new}))])
    };
    stage.model.push(Reply::tool_calls(&[("c1", "Read", json!({"file_path": path}))]));
    stage.model.push(edit("c2", "three", "3"));
    stage.model.push(edit("c3", "two", "2"));
    stage.model.push(Reply::text("Both are changed."));
    let terminal = ready(&stage, &[]);
    say(&terminal, "go");
    terminal.wait_for("Change a.txt?").unwrap();
    for part in ["2   two", "3 − three", "3 + 3", "4   four", "Changing files needs your yes in this mode."]
    {
        terminal.wait_for(part).unwrap();
    }
    let screen = terminal.wait_until("the mark", |screen| screen.contains("› 1  Yes")).unwrap();
    assert!(screen.contains("2  Yes, and don't ask again for edits in this session"), "{screen}");
    terminal.type_text("2").unwrap();
    terminal.wait_for("Both are changed.").unwrap();
    assert_eq!(stage.read("a.txt"), "one\n2\n3\nfour\n");
    terminal.wait_for("Edits freely").unwrap();
}

/// F-0652: what the command is told fits the published schema, and what it prints is shown
/// under the prompt, with its color and its link. After an answer it is told more.
#[tokio::test(flavor = "multi_thread")]
#[cfg(unix)]
async fn a_status_line_of_ones_own() {
    // It says its price itself: the list with the prices can come later than a quick answer.
    let done = json!({"choices": [{"index": 0, "delta": {"content": "Done."}, "finish_reason": "stop"}],
        "usage": {"prompt_tokens": 100, "completion_tokens": 10, "cost": 0.002}});
    let stage = Stage::new([Reply::chunks(vec![done])]).await;
    stage.write(".git/HEAD", "ref: refs/heads/fix/retry\n");
    let folder = stage.home.path().join("blinkcode");
    std::fs::create_dir_all(&folder).unwrap();
    // Moved into place, so that nobody reads half of it.
    let script = "cat > \"$HOME/told\"; mv \"$HOME/told\" \"$HOME/told.json\"; printf '\\033[32mmine %s\\033[0m \\033]8;;https://example.com/7\\033\\\\#7\\033]8;;\\033\\\\\\nsecond row' \
                  \"$(grep -o '\"turns\":[0-9]*' \"$HOME/told.json\")\"; [ -z \"$BLINK_API_KEY\" ] || printf ' key!'";
    let settings = json!({"statusLine": {"command": script}});
    std::fs::write(folder.join("settings.json"), settings.to_string()).unwrap();
    let terminal = ready(&stage, &[]);
    terminal.wait_for("mine \"turns\":0 #7").unwrap();
    let screen = terminal.wait_for("second row").unwrap();
    assert!(screen.find("Asks first") < screen.find("mine") && !screen.contains("key!"), "{screen}");
    let raw = raw(&terminal);
    assert!(raw.contains("38;5;2") && raw.contains("https://example.com/7"), "its color and its link");
    say(&terminal, "go");
    terminal.wait_for("mine \"turns\":1 #7").unwrap();

    let told: serde_json::Value =
        serde_json::from_slice(&std::fs::read(stage.home.path().join("told.json")).unwrap()).unwrap();
    let schema = include_str!("../../../docs/status-line.schema.json");
    let schema = jsonschema::validator_for(&serde_json::from_str(schema).unwrap()).unwrap();
    let problems: Vec<_> = schema.iter_errors(&told).map(|error| error.to_string()).collect();
    assert!(problems.is_empty(), "{problems:?} in {told}");
    assert_eq!(told["workspace"]["branch"], "fix/retry");
    assert_eq!(told["context_window"]["used_tokens"], 110);
    assert!(told["cost"]["total_cost_usd"].as_f64().unwrap() > 0.0, "{told}");
}
