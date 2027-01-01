//! Following the work of the real program, and steering it.

#![allow(clippy::unwrap_used, reason = "a test that can't start its program should fail")]

mod support;

use blinkcode_testkit::look::Marks as _;
use std::time::Duration;

use blinkcode_testkit::{
    Key, Reply, Terminal,
    look::{has_begun, has_choice, is_chosen, is_idle},
};
use serde_json::json;
use support::{person::*, *};

fn ready(stage: &Stage, more: &[(&str, &str)]) -> Terminal {
    let terminal = open(stage, person::ASKS, more);
    terminal.wait_until("the session to begin", has_begun).unwrap();
    terminal
}

fn raw(terminal: &Terminal) -> String {
    String::from_utf8_lossy(&terminal.raw_output()).into_owned()
}

fn wait_for_the_end(terminal: &Terminal) {
    terminal.wait_until("the turn to end", |screen| !screen.contains("esc stop")).unwrap();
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

/// F-0609: folded, then whole on a page of its own, with one key.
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
    terminal.wait_for_marked("/copy").unwrap();
    terminal.press(Key::Enter).unwrap();
    assert_eq!(copied(&terminal).trim_end(), answer.trim_end());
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
    terminal.wait_for_marked("go").unwrap();
    terminal.press(Key::Enter).unwrap();
    // What must be read before a yes: the file, both sides of the change, and each choice.
    for part in ["a.txt", "two", "Yes", "No"] {
        terminal.wait_for(part).unwrap();
    }
    // A folder with a long name takes the room of a row, and then it says so.
    let screen = terminal.screen();
    assert!(screen.contains("−  one") || screen.contains("hidden"), "{screen}");
    // The window is too low for the row that names the keys, and a key that comes too soon does nothing.
    let answers = (0..20).any(|_| {
        terminal.press(Key::Enter).unwrap();
        std::thread::sleep(Duration::from_millis(700));
        !terminal.screen().contains("Yes, this")
    });
    assert!(answers, "{}", terminal.screen());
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
    terminal.wait_for("+  two").unwrap();
    terminal.wait_for("−  one").unwrap();
    let screen = terminal.wait_until("the marked row", |screen| is_chosen(screen, "1 Yes")).unwrap();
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
    terminal.wait_until("the mark", |screen| is_chosen(screen, "1 Yes")).unwrap();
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
    terminal.wait_until("the session to begin", has_begun).unwrap();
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
    terminal.wait_for_marked("my draft").unwrap();
    let before = terminal.raw_output().len();
    terminal.press(Key::Ctrl('l')).unwrap();
    terminal
        .wait_until("a whole new frame", |screen| {
            let raw = terminal.raw_output();
            let new = String::from_utf8_lossy(&raw[before..]).into_owned();
            new.contains("\x1b[2J") && new.contains("my") && screen.marks("my draft")
        })
        .unwrap();
}

/// F-0358, F-0362, F-0216: chosen in the session; the next request has them, and the
/// conversation stays.
#[tokio::test(flavor = "multi_thread")]
async fn model_and_effort_change_and_the_conversation_stays() {
    let stage = Stage::new([Reply::text("One."), Reply::text("Two."), Reply::text("Three.")]).await;
    stage.has_models(&[(MODEL, 200_000), ("test/other", 200_000)]);
    let terminal = ready(&stage, &[]);
    say(&terminal, "first");
    terminal.wait_for("One.").unwrap();
    wait_for_the_end(&terminal);
    terminal.type_text("/effort high").unwrap();
    terminal.wait_for_marked("/effort high").unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("model  thinking high").unwrap();
    say(&terminal, "second");
    terminal.wait_for("Two.").unwrap();
    wait_for_the_end(&terminal);
    let effort = |request: &serde_json::Value| request["reasoning"]["effort"].clone();
    let asked = stage.asked();
    assert!(effort(&asked[0]) != "high" && effort(&asked[1]) == "high", "{asked:?}");
    terminal.type_text("/model test/other").unwrap();
    terminal.wait_for_marked("test/other").unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("other  thinking high    ?  Ask first on").unwrap();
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
    terminal.wait_for("esc stop").unwrap();
    terminal.type_text("third").unwrap();
    terminal.wait_for_marked("third").unwrap();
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
    // 4P49: the files of Claude Code count, so they are named as well.
    let theirs = stage.home.path().join(".claude");
    std::fs::create_dir_all(&theirs).unwrap();
    std::fs::write(theirs.join("settings.json"), r#"{"permissions": {"ask": ["Bash(git push *)"]}}"#)
        .unwrap();
    let terminal = ready(&stage, &[]);
    terminal.resize(60, 160).unwrap();
    say(&terminal, "go");
    terminal.wait_for("word word").unwrap();
    terminal.type_text("/status").unwrap();
    terminal.wait_for_marked("/status").unwrap();
    terminal.press(Key::Enter).unwrap();
    let parts =
        [env!("CARGO_PKG_VERSION"), "test/model", "low", "Askfirst", "BLINK_API_KEY", "blinkcode--resume"];
    let more = [
        "1allow,1ask,1deny",
        "settings.json:",
        "Thinkingsetin",
        "~/.claude/settings.json,~/blinkcode/settings.json",
    ];
    // It opens at once, and what has to be read from files comes a moment later.
    let shows = |parts: &[&str]| {
        terminal.wait_until(&format!("all of {parts:?}"), |screen| {
            // A long path goes over several rows, in the middle of a word.
            let joined = screen.split_whitespace().collect::<String>().replace('\\', "/");
            parts.iter().all(|part| joined.contains(part))
        })
    };
    shows(&parts).unwrap();
    let screen = shows(&more).unwrap();
    assert!(!screen.contains("details") && !screen.contains("Trust"), "{screen}");
    assert!(!screen.contains("esc stop"), "here Esc goes back\n{screen}");
    terminal.press(Key::Escape).unwrap();
    terminal.wait_for("esc stop").unwrap();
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
    // With that file nobody can ask about the account, and a card says so. It comes when it likes, so it goes first.
    terminal.wait_for("Couldn't read a certificate from").unwrap();
    terminal.wait_for("esc leave it").unwrap();
    terminal.press(Key::Escape).unwrap();
    terminal.wait_until("the card to go", is_idle).unwrap();
    say(&terminal, "/status");
    terminal.wait_for("This session").unwrap();
    wait_for_words(&terminal, "Proxy http://proxy.example:3128");
    let first = terminal.screen();
    terminal.press(Key::Escape).unwrap();
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    say(&terminal, "/doctor");
    wait_for_words(&terminal, "Own certificate can't be used.");
    let screen = first + &terminal.screen();
    let joined: String = screen.split_whitespace().collect();
    for part in [
        "Proxyhttp://proxy.example:3128,butnotfor127.0.0.1,.corp.example",
        "Certificatescan'tbeused.",
        "Couldn'treadacertificatefrom",
        "odd.pem",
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
    for part in ["2     two", "3  −  three", "3  +  3", "4     four", "This mode asks before changing files"]
    {
        terminal.wait_for(part).unwrap();
    }
    let screen = terminal.wait_until("the mark", |screen| is_chosen(screen, "1 Yes")).unwrap();
    assert!(has_choice(&screen, "2 Yes, and don't ask again for edits in this session"), "{screen}");
    terminal.type_text("2").unwrap();
    terminal.wait_for("Both are changed.").unwrap();
    assert_eq!(stage.read("a.txt"), "one\n2\n3\nfour\n");
    terminal.wait_for("Accept edits").unwrap();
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
    assert!(screen.find("Ask first") < screen.find("mine") && !screen.contains("key!"), "{screen}");
    let edge = |words: &str| screen.lines().find_map(|row| Some(row[..row.find(words)?].chars().count()));
    assert_eq!(edge("mine"), edge("?  Ask first"), "on one edge with the line above: {screen}");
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

/// The path of a script can have a space, on Windows too, where `cmd` reads quotes in its own way.
#[tokio::test(flavor = "multi_thread")]
async fn a_status_line_whose_command_has_quotes() {
    let stage = Stage::new([]).await;
    let folder = stage.home.path().join("blinkcode");
    std::fs::create_dir_all(folder.join("my lines")).unwrap();
    let (name, text, start) = if cfg!(windows) {
        ("one.cmd", "@echo mine [%~1]\r\n", "")
    } else {
        ("one.sh", "echo \"mine [$1]\"\n", "sh ")
    };
    let script = folder.join("my lines").join(name);
    std::fs::write(&script, text).unwrap();
    let command = format!("{start}\"{}\" \"a b\"", script.display());
    let settings = json!({"statusLine": {"command": command}});
    std::fs::write(folder.join("settings.json"), settings.to_string()).unwrap();
    let terminal = ready(&stage, &[]);
    terminal.wait_for("mine [a b]").unwrap();
}

/// F-0618: each view has its own changes, new files too, and none of the others'.
#[tokio::test(flavor = "multi_thread")]
#[cfg(unix)]
async fn the_changes_of_a_turn_a_commit_and_a_branch() {
    let stage = Stage::new([]).await;
    let git = "git -c user.name=t -c user.email=t@example.com";
    let set_up = format!(
        "git init -q -b main . && printf 'one\\ntwo\\n' > a.txt && echo kept > b.txt && git add a.txt b.txt \
         && {git} commit -qm start && git switch -qc work && echo branch > on-branch.txt \
         && git add on-branch.txt && {git} commit -qm more"
    );
    let done =
        std::process::Command::new("sh").args(["-c", &set_up]).current_dir(stage.project.path()).status();
    assert!(done.unwrap().success());
    let path = |name: &str| stage.project.path().join(name);
    for (id, name, old, new) in [("1", "a.txt", "one", "ONE"), ("2", "b.txt", "kept", "changed")] {
        let arguments = json!({"file_path": path(name), "old_string": old, "new_string": new});
        stage.model.push(Reply::tool_calls(&[(&format!("r{id}"), "Read", json!({"file_path": path(name)}))]));
        stage.model.push(Reply::tool_calls(&[(&format!("e{id}"), "Edit", arguments)]));
        stage.model.push(Reply::text(&format!("Turn {id} is done.")));
    }
    let terminal = open(&stage, &["--permission-mode", "acceptEdits"], &[]);
    terminal.wait_until("the session to begin", has_begun).unwrap();
    for turn in ["1", "2"] {
        say(&terminal, &format!("change number {turn}"));
        terminal.wait_for(&format!("Turn {turn} is done.")).unwrap();
        wait_for_the_end(&terminal);
    }
    stage.write("not-known.txt", "brand new\n");
    stage.write(".env", "PORT=3000\nPASSWORD=nobody-reads-this\n");
    let view = |what: &str, title: &str| {
        terminal.type_text(&format!("/diff {what}")).unwrap();
        terminal.wait_for_marked(&format!("/diff {what}")).unwrap();
        terminal.press(Key::Enter).unwrap();
        terminal.wait_for(title).unwrap();
        terminal.wait_for("esc back").unwrap();
        let screen = terminal.screen();
        terminal.press(Key::Escape).unwrap();
        terminal.wait_until("the prompt again", |screen| !screen.contains("esc back")).unwrap();
        screen[screen.find(title).unwrap()..].to_owned()
    };
    let turn = view("turn 1", "Changed in turn 1: 1 file, +1 −1");
    assert!(turn.contains("+  ONE") && !turn.contains("b.txt"), "{turn}");
    let commit = view("commit", "Changed since the last commit: 4 files, +3 −2");
    assert!(commit.contains("+  brand new") && commit.contains("+  changed"), "{commit}");
    assert!(!commit.contains("on-branch.txt"), "{commit}");
    assert!(commit.contains(".env") && !commit.contains("nobody-reads-this"), "{commit}");
    let branch = view("branch", "Changed on this branch: 5 files, +4 −2");
    assert!(branch.contains("on-branch.txt") && branch.contains("+  ONE"), "{branch}");
}

/// 4P36: the start of the conversation and `/diff` show one list: what the session changed and nobody has committed yet. What others changed
/// is named below it. A commit takes away what it holds, and what comes after it counts from there.
#[tokio::test(flavor = "multi_thread")]
#[cfg(unix)]
async fn the_start_and_the_page_of_changes_say_the_same() {
    let stage = where_work_lies().await;
    edits(&stage);
    let terminal = open_high(&stage, &["--dangerously-skip-permissions"], &[]);
    say(&terminal, "change it");
    terminal.wait_for("It is changed.").unwrap();
    wait_for_the_end(&terminal);
    wait_for_the_changes(&terminal, "1 file changed  +1 −1   /diff");
    say(&terminal, "/diff");
    terminal.wait_for("Changed in this session, not committed yet: 1 file, +1 −1").unwrap();
    let screen = terminal.wait_for("2 more files changed outside this session").unwrap();
    assert!(screen.contains("a.txt") && !screen.contains("theirs.txt"), "{screen}");
    terminal.type_text("c").unwrap();
    let screen = terminal.wait_for("Changed since the last commit: 3 files, +5 −1").unwrap();
    assert!(screen.contains("theirs.txt") && screen.contains("notes.md"), "{screen}");
    terminal.type_text("s").unwrap();
    terminal.wait_for("not committed yet: 1 file, +1 −1").unwrap();
    terminal.press(Key::Escape).unwrap();
    terminal.wait_until("the prompt again", |screen| !screen.contains("esc back")).unwrap();
    // A command of the person is no work of the session, and takes nothing from it.
    runs(&terminal, "echo more > more.txt; echo ran it");
    terminal.wait_until("its end", |screen| screen.lines().any(|row| row.trim() == "ran it")).unwrap();
    wait_for_the_end(&terminal);
    wait_for_the_changes(&terminal, "1 file changed  +1 −1   /diff");

    let commit = json!({"command": "git -c user.name=t -c user.email=t@example.com commit -qm more a.txt"});
    stage.model.push(Reply::tool_calls(&[("c1", "Bash", commit)]));
    stage.model.push(Reply::text("It is committed."));
    say(&terminal, "commit it");
    terminal.wait_for("It is committed.").unwrap();
    let is_quiet = |screen: &str| row_of_the_folder(screen).is_some_and(|row| !row.contains("changed"));
    terminal.wait_until("nothing to be left", is_quiet).unwrap();

    let path = stage.project.path().join("a.txt");
    let edit = json!({"file_path": path, "old_string": "two", "new_string": "two\nthree"});
    stage.model.push(Reply::tool_calls(&[("e2", "Edit", edit)]));
    stage.model.push(Reply::text("There is more."));
    say(&terminal, "add a line");
    terminal.wait_for("There is more.").unwrap();
    wait_for_the_end(&terminal);
    wait_for_the_changes(&terminal, "1 file changed  +1   /diff");
    assert_eq!(leave(terminal), 0);
}

/// What the session has changed, at the right of the folder.
#[cfg(unix)]
fn wait_for_the_changes(terminal: &Terminal, count: &str) {
    let says = |screen: &str| row_of_the_folder(screen).is_some_and(|row| row.ends_with(count));
    terminal.wait_until(&format!("the start to say {count:?}"), says).unwrap();
}

/// In a window so high that the start stays in sight.
#[cfg(unix)]
fn open_high(stage: &Stage, args: &[&str], more: &[(&str, &str)]) -> Terminal {
    let terminal = open(stage, args, more);
    terminal.resize(70, 100).unwrap();
    terminal.wait_until("the session to begin", has_begun).unwrap();
    terminal
}

/// 4P36: without Git it is what the session changed, and no commit is spoken of.
#[tokio::test(flavor = "multi_thread")]
#[cfg(unix)]
async fn without_git_the_page_shows_the_session() {
    let stage = Stage::new([]).await;
    stage.write("a.txt", "one\n");
    edits(&stage);
    let terminal = open_high(&stage, &["--dangerously-skip-permissions"], &[]);
    say(&terminal, "change it");
    terminal.wait_for("It is changed.").unwrap();
    wait_for_the_end(&terminal);
    wait_for_the_changes(&terminal, "1 file changed  +1 −1   /diff");
    say(&terminal, "/diff");
    let screen = terminal.wait_for("Changed in this session: 1 file, +1 −1").unwrap();
    assert!(!screen.contains("last commit") && screen.contains("t last turn"), "{screen}");
}

/// 4P7: the start names the branch that is there now, also when the agent or the person went to another one.
#[tokio::test(flavor = "multi_thread")]
#[cfg(unix)]
async fn the_start_follows_to_another_branch() {
    let stage = where_work_lies().await;
    let switch = json!({"command": "git switch -qc look/one"});
    stage.model.push(Reply::tool_calls(&[("c1", "Bash", switch)]));
    stage.model.push(Reply::text("It is another one."));
    let terminal = open_high(&stage, &["--dangerously-skip-permissions"], &[]);
    let is_on = |branch: &str| {
        let words = format!("on {branch}");
        move |screen: &str| row_of_the_folder(screen).is_some_and(|row| row.ends_with(&words))
    };
    say(&terminal, "go to another branch");
    terminal.wait_for("It is another one.").unwrap();
    terminal.wait_until("the new branch", is_on("look/one")).unwrap();
    wait_for_the_end(&terminal);
    runs(&terminal, "git switch -qc look/two");
    terminal.wait_until("the one the person went to", is_on("look/two")).unwrap();
}

/// The person runs a command of their own.
#[cfg(unix)]
fn runs(terminal: &Terminal, command: &str) {
    terminal.type_text(&format!("!{command}")).unwrap();
    // Enter right behind it would be part of a paste.
    let is_typed = |screen: &str| screen.lines().any(|row| row.trim().ends_with(command));
    terminal.wait_until("the command", is_typed).unwrap();
    terminal.press(Key::Enter).unwrap();
}

/// A repository in which somebody had begun something.
#[cfg(unix)]
async fn where_work_lies() -> Stage {
    let stage = Stage::apart().await;
    let git = "git -c user.name=t -c user.email=t@example.com";
    stage.write("a.txt", "one\n");
    stage.write("theirs.txt", "one\n");
    let set_up = format!("git init -q -b main . && git add a.txt theirs.txt && {git} commit -qm start");
    let done =
        std::process::Command::new("sh").args(["-c", &set_up]).current_dir(stage.project.path()).status();
    assert!(done.unwrap().success());
    stage.write("theirs.txt", "one\ntwo\nthree\n");
    stage.write("notes.md", "remember\nthis\n");
    stage
}

/// The model changes one line of `a.txt`.
#[cfg(unix)]
fn edits(stage: &Stage) {
    let path = stage.project.path().join("a.txt");
    let edit = json!({"file_path": path, "old_string": "one", "new_string": "two"});
    stage.model.push(Reply::tool_calls(&[("r1", "Read", json!({"file_path": path}))]));
    stage.model.push(Reply::tool_calls(&[("e1", "Edit", edit)]));
    stage.model.push(Reply::text("It is changed."));
}

/// Stands in front of Git and tells what changed only when somebody lets it.
#[cfg(unix)]
struct SlowGit(std::path::PathBuf);

#[cfg(unix)]
impl SlowGit {
    fn new(stage: &Stage) -> Self {
        use std::os::unix::fs::PermissionsExt;
        let place = stage.home.path().join("shims");
        std::fs::create_dir_all(&place).unwrap();
        let script = r#"#!/bin/sh
here=$(dirname "$0")
PATH="${PATH#*:}"
case " $* " in
  *" diff "*) : > "$here/waits"; while [ ! -e "$here/go" ]; do sleep 0.02; done ;;
esac
git "$@"
code=$?
case " $* " in *" ls-files "*) : > "$here/told" ;; esac
exit $code
"#;
        std::fs::write(place.join("git"), script).unwrap();
        std::fs::set_permissions(place.join("git"), std::fs::Permissions::from_mode(0o755)).unwrap();
        Self(place)
    }

    /// The variable with which a program finds it first.
    fn path(&self) -> String {
        format!("{}:{}", self.0.display(), std::env::var("PATH").unwrap())
    }

    async fn waits(&self) {
        until_there(&self.0.join("waits")).await;
    }

    /// Lets it go on, until it has told everything once.
    async fn tells(&self) {
        std::fs::write(self.0.join("go"), "").unwrap();
        until_there(&self.0.join("told")).await;
    }
}

#[cfg(unix)]
async fn until_there(file: &std::path::Path) {
    let began = std::time::Instant::now();
    while !file.exists() {
        assert!(began.elapsed() < HANGS, "{} never came", file.display());
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// 4P36: the session knows its files by itself, so the number comes while Git hangs. What Git knows better, it takes away
/// when it answers.
#[tokio::test(flavor = "multi_thread")]
#[cfg(unix)]
async fn a_git_that_hangs_holds_up_no_number() {
    let stage = where_work_lies().await;
    edits(&stage);
    let git = SlowGit::new(&stage);
    let terminal = open_high(&stage, &["--dangerously-skip-permissions"], &[("PATH", &git.path())]);
    say(&terminal, "change it");
    terminal.wait_for("It is changed.").unwrap();
    wait_for_the_end(&terminal);
    git.waits().await;
    wait_for_the_changes(&terminal, "1 file changed  +1 −1   /diff");
    runs(&terminal, "git -c user.name=t -c user.email=t@example.com commit -qm more a.txt; echo ran it");
    terminal.wait_until("its end", |screen| screen.lines().any(|row| row.trim() == "ran it")).unwrap();
    wait_for_the_changes(&terminal, "1 file changed  +1 −1   /diff");
    git.tells().await;
    let is_quiet = |screen: &str| row_of_the_folder(screen).is_some_and(|row| !row.contains("changed"));
    terminal.wait_until("nothing to be left", is_quiet).unwrap();
    assert_eq!(leave(terminal), 0);
}

/// 2A10: what lay there when the session began isn't its work, also when somebody goes on with it later.
#[tokio::test(flavor = "multi_thread")]
#[cfg(unix)]
async fn the_start_leaves_out_what_lay_there_before() {
    let stage = where_work_lies().await;
    edits(&stage);
    let is_ours =
        |screen: &str| row_of_the_folder(screen).is_some_and(|row| row.contains("1 file changed  +1 −1"));
    let terminal = open_high(&stage, &["--dangerously-skip-permissions"], &[]);
    say(&terminal, "change it");
    terminal.wait_for("It is changed.").unwrap();
    wait_for_the_end(&terminal);
    wait_for_the_changes(&terminal, "1 file changed  +1 −1   /diff");
    // It stays when the folder is looked at once more.
    runs(&terminal, "echo looked");
    let has_run = |screen: &str| screen.lines().any(|row| row.trim() == "looked");
    terminal.wait_until("what it printed", has_run).unwrap();
    std::thread::sleep(Duration::from_millis(700));
    assert!(is_ours(&terminal.screen()), "{}", terminal.screen());
    assert_eq!(leave(terminal), 0);

    let terminal = open_high(&stage, &["--dangerously-skip-permissions", "--continue"], &[]);
    terminal.wait_for("It is changed.").unwrap();
    terminal.wait_until("the start to know the work of before", is_ours).unwrap();
    assert_eq!(leave(terminal), 0);
}

/// F-0577: one press doesn't end it. Afterwards the terminal is as it was, and the line that is
/// left opens the session again.
#[tokio::test(flavor = "multi_thread")]
#[cfg(unix)]
async fn leaving_restores_the_terminal_and_says_how_to_go_on() {
    let stage = Stage::new([]).await;
    // macOS sets `pendin` by itself while keys are waiting.
    let script = "settings() { stty -a | sed 's/-*pendin//'; }; settings > before; echo earlier text; \
                  \"$BLINKCODE\" \"$@\"; echo \"code=$?\"; settings > after; diff before after && echo same settings; \
                  read go_on; \"$BLINKCODE\" --resume \"$go_on\"";
    let ways: [&dyn Fn(&Terminal); 3] = [
        &|terminal| {
            terminal.type_text("/exit").unwrap();
            terminal.wait_for_marked("/exit").unwrap();
            terminal.press(Key::Enter).unwrap();
        },
        &|terminal| twice(terminal, 'd'),
        &|terminal| twice(terminal, 'c'),
    ];
    for leave in ways {
        stage.model.push(Reply::text("The answer is 42."));
        let terminal = open_shell(&stage, script, &[]);
        terminal.wait_until("the session to begin", has_begun).unwrap();
        say(&terminal, "what is it?");
        terminal.wait_for("The answer is 42.").unwrap();
        wait_for_the_end(&terminal);
        leave(&terminal);
        terminal.wait_for("code=0").unwrap();
        terminal.wait_for("same settings").unwrap();
        let screen = terminal.screen();
        assert!(screen.contains("earlier text") && !is_idle(&screen), "{screen}");
        let seen = raw(&terminal);
        let end = &seen[seen.rfind("\x1b[?1049l").unwrap() - 200..];
        for code in ["?2004l", "?1006l", "?1004l", "?25h", "<u"] {
            assert!(end.contains(&format!("\x1b[{code}")), "{code} is missing in {end:?}");
        }
        let line = screen.lines().find(|line| line.contains("--resume")).unwrap();
        terminal.type_text(&format!("{}\r", line.split_whitespace().last().unwrap())).unwrap();
        terminal.wait_for("The answer is 42.").unwrap();
        terminal.wait_for_marked("what is it?").unwrap();
    }
}

#[cfg(unix)]
fn twice(terminal: &Terminal, letter: char) {
    terminal.press(Key::Ctrl(letter)).unwrap();
    terminal.wait_for(&format!("ctrl+{letter} again leaves")).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    assert!(!terminal.screen().contains("code="), "one press doesn't end it");
    terminal.press(Key::Ctrl(letter)).unwrap();
}

/// F-0610: by block, by prompt, to both ends, and each block is opened or copied with a key.
#[tokio::test(flavor = "multi_thread")]
#[cfg(unix)]
async fn every_block_is_reached_and_copied_with_the_keyboard() {
    let stage = Stage::new([]).await;
    let path = stage.write("a.txt", "the content\n");
    stage.model.push(Reply::tool_calls(&[("c1", "Read", json!({"file_path": path}))]));
    stage.model.push(Reply::text("The first answer."));
    stage.model.push(Reply::text("The second answer."));
    let terminal = ready(&stage, &[("SSH_CONNECTION", "1 2 3 4"), ("SSH_TTY", "/dev/pts/1")]);
    for (prompt, answer) in
        [("first question", "The first answer."), ("second question", "The second answer.")]
    {
        say(&terminal, prompt);
        terminal.wait_for(answer).unwrap();
        wait_for_the_end(&terminal);
    }
    let copied = || {
        let seen = raw(&terminal);
        let codes = seen.split("\x1b]52;c;").skip(1);
        codes.map(|code| decoded(&code[..code.find(['\x07', '\x1b']).unwrap()])).collect::<Vec<_>>()
    };
    say(&terminal, "/search");
    terminal.wait_for("▸").unwrap();
    terminal.press(Key::Escape).unwrap();
    terminal.wait_for("{ } prompts").unwrap();
    // To the start, then block by block to the end, each one copied.
    terminal.type_text("g").unwrap();
    for block in 0..8 {
        terminal.type_text("c").unwrap();
        terminal.wait_until("a copy", |_| copied().len() > block).unwrap();
        std::thread::sleep(Duration::from_millis(60));
        terminal.type_text("j").unwrap();
        std::thread::sleep(Duration::from_millis(60));
    }
    let all = copied();
    for block in
        ["first question", "the content", "The first answer.", "second question", "The second answer."]
    {
        assert!(all.iter().any(|text| text.contains(block)), "{block} is missing in {all:?}");
    }
    for (key, block) in [("{", "second question"), ("{", "first question"), ("}", "second question")] {
        let before = copied().len();
        terminal.type_text(key).unwrap();
        std::thread::sleep(Duration::from_millis(60));
        terminal.type_text("c").unwrap();
        terminal.wait_until("a copy", |_| copied().len() > before).unwrap();
        assert_eq!(copied().last().unwrap(), block);
    }
    terminal.press(Key::Escape).unwrap();
    terminal.type_text("and on").unwrap();
    terminal.wait_for_marked("and on").unwrap();
}

/// F-0639: one for a question and one for the end, while the window is in the back; none while
/// it is in front.
#[tokio::test(flavor = "multi_thread")]
#[cfg(unix)]
async fn a_notice_only_while_somebody_looks_elsewhere() {
    for is_away in [true, false] {
        let stage = Stage::new([]).await;
        let path = stage.write("a.txt", "one\n");
        let edit = json!({"file_path": path, "old_string": "one", "new_string": "two"});
        stage.model.push(Reply::tool_calls(&[("c1", "Read", json!({"file_path": path}))]));
        stage.model.push(Reply::tool_calls(&[("c2", "Edit", edit)]).with_pause(Duration::from_millis(100)));
        stage.model.push(Reply::text("Done.").with_pause(Duration::from_millis(300)));
        let terminal = ready(&stage, &[("TERM_PROGRAM", "iTerm.app")]);
        say(&terminal, "go");
        let elsewhere = || {
            if is_away {
                terminal.send(b"\x1b[O").unwrap();
            }
        };
        elsewhere();
        terminal.wait_until("the mark", |screen| is_chosen(screen, "1 Yes")).unwrap();
        let notices = || raw(&terminal).matches("\x1b]9;").count();
        assert_eq!(notices(), usize::from(is_away), "the question");
        // Whoever comes back needs a moment to read, so the question takes no key before it says so again.
        terminal.wait_for("enter").unwrap();
        let is_ready = || raw(&terminal).matches("enter").count();
        let before = is_ready();
        terminal.send(b"\x1b[I").unwrap();
        terminal.wait_until("the question to take keys again", |_| is_ready() > before).unwrap();
        terminal.press(Key::Enter).unwrap();
        elsewhere();
        terminal.wait_for("Done.").unwrap();
        wait_for_the_end(&terminal);
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(notices(), 2 * usize::from(is_away), "the question and the end");
    }
}

/// F-0650: into every screen and back, and the prompt is there each time.
#[tokio::test(flavor = "multi_thread")]
async fn every_screen_opens_and_closes_with_the_keyboard() {
    let stage = Stage::new([Reply::text("An answer.")]).await;
    let terminal = ready(&stage, &[]);
    say(&terminal, "hello");
    terminal.wait_for("An answer.").unwrap();
    wait_for_the_end(&terminal);
    let screens: [(&[u8], &str); 14] = [
        (b"?", "run a command"),
        (b"\x10", "/help"),
        (b"\x12", "hello"),
        (b"\x14", "Nothing runs in the background"),
        (b"\x0f", "{ } prompts"),
        (b"\x1b[112;3u", "context"),
        (b"\x1b[116;3u", "For hard problems"),
        (b"/theme ", "auto"),
        (b"/mode ", "Asks before edits"),
        (b"/resume ", "/resume"),
        (b"/usage\r", "Last 7 days"),
        (b"/status\r", "This session"),
        (b"/trust\r", "Nothing in this project is waiting for your trust"),
        (b"/diff turn\r", "Nothing changed"),
    ];
    for (keys, shows) in screens {
        // A person takes a moment before Enter, or it would be part of a paste.
        let (typed, enter) = keys.split_at(keys.len() - usize::from(keys.ends_with(b"\r")));
        terminal.send(typed).unwrap();
        std::thread::sleep(Duration::from_millis(80));
        if !enter.is_empty() {
            terminal.send(enter).unwrap();
        }
        terminal.wait_for(shows).unwrap();
        terminal.press(Key::Escape).unwrap();
        std::thread::sleep(Duration::from_millis(80));
        terminal.press(Key::Ctrl('u')).unwrap();
        std::thread::sleep(Duration::from_millis(80));
        terminal.type_text("still here").unwrap();
        terminal.wait_for_marked("still here").unwrap_or_else(|error| panic!("after {shows}: {error}"));
        terminal.press(Key::Ctrl('u')).unwrap();
        terminal.wait_until("an empty prompt", |screen| !screen.contains("still here")).unwrap();
    }
    assert_eq!(stage.asked().len(), 1);
}

/// F-0654: afterwards the whole conversation is in the terminal's own scrollback, once and in
/// order, under what the shell printed before and above what it prints next.
#[tokio::test(flavor = "multi_thread")]
#[cfg(unix)]
async fn an_inline_session_stays_in_the_scrollback() {
    let stage = Stage::new([]).await;
    let path = stage.write("a.txt", "one\n");
    // On a Mac the folder for temporary files is a link, and the program works in the real one.
    let path = if cfg!(unix) { path.canonicalize().unwrap() } else { path };
    let long = |name: &str| (1..=30).map(|line| format!("- {name} line {line}\n")).collect::<String>();
    stage.model.push(Reply::text(&long("first")));
    stage.model.push(Reply::tool_calls(&[("c1", "Read", json!({"file_path": path}))]));
    stage.model.push(Reply::text(&long("second")));
    let script = "echo before; \"$BLINKCODE\" --inline; echo after";
    let terminal = open_shell(&stage, script, &[]);
    terminal.wait_until("the session to begin", has_begun).unwrap();
    for (prompt, last) in [("the first prompt", "first line 30"), ("the second prompt", "second line 30")] {
        say(&terminal, prompt);
        terminal.wait_for(last).unwrap();
        wait_for_the_end(&terminal);
    }
    // While it runs, the prompt stands under the text, and lists open and close.
    terminal.type_text("/").unwrap();
    terminal.wait_for_marked("/help").unwrap();
    terminal.press(Key::Escape).unwrap();
    terminal.wait_until("the list to close", |screen| !screen.marks("/help")).unwrap();
    terminal.press(Key::Ctrl('u')).unwrap();
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    twice(&terminal, 'd');
    terminal.wait_for("after").unwrap();

    let seen = raw(&terminal);
    assert!(
        !seen.contains("\x1b[?1049h") && !seen.contains("\x1b[?1000h"),
        "the window stays the terminal's"
    );
    let all = terminal.scrollback();
    let mut from = 0;
    let lines = |name: &str| (1..=30).map(|line| format!("{name} line {line}\n")).collect::<Vec<_>>();
    // The start is the first thing of the conversation here as well.
    let start = format!("v{}\n", env!("CARGO_PKG_VERSION"));
    let mut wanted = vec!["before\n".to_owned(), start, "›   the first prompt".to_owned()];
    wanted.extend(lines("first"));
    wanted.extend(["›   the second prompt".to_owned(), "Read        a.txt".to_owned()]);
    wanted.extend(lines("second"));
    wanted.push("after\n".to_owned());
    for text in &wanted {
        let at = all[from..]
            .find(text.as_str())
            .unwrap_or_else(|| panic!("{text:?} is missing or not in order in\n{all}"));
        from += at + text.len();
        assert_eq!(all.matches(text.as_str()).count(), 1, "{text:?} is there more than once in\n{all}");
    }
    assert!(!is_idle(&all), "nothing of the prompt is left\n{all}");
}

/// F-0632: the list, a look into one, a word to it, back to the same draft; the others go on, and
/// one is stopped.
#[tokio::test(flavor = "multi_thread")]
async fn agents_are_watched_told_and_stopped() {
    let stage = Stage::new([]).await;
    let task = |part: &str| json!({"description": part, "prompt": format!("Work on {part}."), "run_in_background": true});
    stage
        .model
        .push(Reply::tool_calls(&[("c1", "Task", task("the parser")), ("c2", "Task", task("the printer"))]));
    // Neither ends by itself while the test looks at it.
    let long = |part: &str| {
        Reply::text(&format!("I look at {part}. {}", "word ".repeat(2_000)))
            .with_pause(Duration::from_millis(50))
    };
    stage.model.answer_to("Work on the parser.", long("the parser"));
    stage.model.answer_to("Work on the printer.", long("the printer"));
    stage.model.push(Reply::text("Both are at work."));
    let terminal = ready(&stage, &[]);
    say(&terminal, "go");
    terminal.wait_for("Both are at work.").unwrap();
    terminal.wait_for("2 agents").unwrap();
    terminal.type_text("my draft").unwrap();
    terminal.wait_for_marked("my draft").unwrap();

    terminal.press(Key::Ctrl('t')).unwrap();
    terminal.wait_for("the parser").unwrap();
    terminal.wait_for("the printer").unwrap();
    terminal.type_text("printer").unwrap();
    terminal.wait_until("only the one that fits", |screen| !screen.contains("the parser")).unwrap();
    terminal.press(Key::Enter).unwrap();
    // Its first words stand in the list too, so they don't say that it is open.
    terminal.wait_for("esc back").unwrap();
    terminal.wait_for("I look at the printer.").unwrap();
    assert!(!terminal.screen().contains("my draft"), "each has a prompt of its own");
    say(&terminal, "be brief");
    terminal.press(Key::Escape).unwrap();
    terminal.wait_for_marked("my draft").unwrap();
    terminal.wait_for("Both are at work.").unwrap();
    assert!(terminal.screen().contains("2 agents"), "looking stops nobody\n{}", terminal.screen());

    terminal.press(Key::Ctrl('t')).unwrap();
    terminal.wait_for("the parser").unwrap();
    terminal.type_text("parser").unwrap();
    terminal.wait_until("only the one that fits", |screen| !screen.contains("the printer")).unwrap();
    terminal.press(Key::Ctrl('x')).unwrap();
    terminal.wait_for("ctrl+x again stops").unwrap();
    terminal.press(Key::Ctrl('x')).unwrap();
    for _ in 0..2 {
        terminal.press(Key::Escape).unwrap();
        std::thread::sleep(Duration::from_millis(80));
    }
    terminal.wait_for("1 agent ").unwrap();
    terminal.wait_for_marked("my draft").unwrap();
}

/// Over a slow line Enter and the words behind it come in one piece. That is no paste for the prompt behind
/// the list: the agent opens, and the words are for it.
#[tokio::test(flavor = "multi_thread")]
async fn enter_and_words_in_one_piece_open_the_agent_and_stand_in_its_prompt() {
    let stage = Stage::new([]).await;
    let task = json!({"description": "the printer", "prompt": "Work on it.", "run_in_background": true});
    stage.model.push(Reply::tool_calls(&[("c1", "Task", task)]));
    let long = Reply::text(&format!("I look at the printer. {}", "word ".repeat(2_000)));
    stage.model.answer_to("Work on it.", long.with_pause(Duration::from_millis(50)));
    stage.model.push(Reply::text("It is at work."));
    let terminal = ready(&stage, &[]);
    say(&terminal, "go");
    terminal.wait_for("It is at work.").unwrap();
    terminal.type_text("my draft").unwrap();
    terminal.wait_for_marked("my draft").unwrap();
    terminal.press(Key::Ctrl('t')).unwrap();
    terminal.wait_for("the printer").unwrap();
    terminal.type_text("print").unwrap();
    terminal.wait_for("Filter  print").unwrap();

    terminal.send(b"\rbe brief").unwrap();
    terminal.wait_for("esc back").unwrap();
    terminal.wait_for_marked("be brief").unwrap();
    terminal.press(Key::Escape).unwrap();
    let screen = terminal.wait_for_marked("my draft").unwrap();
    assert!(!screen.contains("be brief"), "{screen}");
}

/// F-0633: 200 agents, of which as many ask as may work at once. Tab goes to each question in
/// turn, the list says who needs somebody, and a few letters find any of them.
#[tokio::test(flavor = "multi_thread")]
async fn two_hundred_agents_are_grouped_filtered_and_the_ones_that_ask_come_in_turn() {
    let stage = Stage::new([]).await;
    let task = |n: usize| {
        let input = json!({"description": format!("part {n}"), "prompt": format!("Work on part {n}."),
            "run_in_background": true});
        (format!("c{n}"), input)
    };
    let calls: Vec<_> = (1..=200).map(task).collect();
    let calls: Vec<_> = calls.iter().map(|(id, input)| (id.as_str(), "Task", input.clone())).collect();
    stage.model.push(Reply::tool_calls(&calls));
    let path = stage.project.path().join("part.txt");
    let write = json!({"file_path": path, "content": "x"});
    stage.model.answer_to("Work on part", Reply::tool_calls(&[("w", "Write", write)]));
    stage.model.push(Reply::text("All of them are at work."));
    let terminal = ready(&stage, &[]);
    say(&terminal, "go");
    // So many at once are asked about first.
    terminal.wait_for("Let 200 agents work at the same time?").unwrap();
    terminal.wait_until("the mark", |screen| is_chosen(screen, "1 Start them")).unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("15 more waiting").unwrap();

    let asks = |screen: &str| {
        let row = screen.lines().find(|row| row.contains("more waiting"))?;
        Some(row.split(':').next()?.trim().to_owned())
    };
    let mut seen = std::collections::BTreeSet::new();
    let first = asks(&terminal.screen()).unwrap();
    let mut now = first.clone();
    for _ in 0..16 {
        seen.insert(now.clone());
        terminal.press(Key::Tab).unwrap();
        let is_next = |screen: &str| asks(screen).is_some_and(|name| name != now);
        terminal.wait_until("the next one that asks", is_next).unwrap();
        now = asks(&terminal.screen()).unwrap();
    }
    assert_eq!((seen.len(), now), (16, first), "each came once, and then the first again");
    assert!(!path.exists(), "nobody said yes");

    terminal.press(Key::Ctrl('t')).unwrap();
    terminal.wait_for("200 agents").unwrap();
    terminal.wait_for("16 need you").unwrap();
}

/// F-0643: on a light screen every color that carries words has the contrast that reading needs,
/// the marked theme is seen at once, and the chosen one is there at the next start.
#[tokio::test(flavor = "multi_thread")]
#[cfg(unix)]
async fn colors_are_readable_on_a_light_screen_and_a_theme_is_kept() {
    use blinkcode_testkit::Answers;
    let stage = Stage::new([]).await;
    let path = stage.write("a.rs", "// A note.\nfn one() -> u32 {\n    1\n}\n");
    let edit = json!({"file_path": path, "old_string": "    1", "new_string": "    \"two\".len()"});
    stage.model.push(Reply::tool_calls(&[
        ("c1", "Read", json!({"file_path": path})),
        ("c2", "Read", json!({"file_path": stage.project.path().join("missing.rs")})),
    ]));
    stage.model.push(Reply::tool_calls(&[("c3", "Edit", edit)]));
    stage.model.push(Reply::text("## Done\n\n`one` is *changed*, see [the page](https://example.com).\n\n```rust\n// new\nlet a: u32 = 1;\n```"));
    let light = || Answers::modern("rgb:20/24/2c", "rgb:ff/ff/ff");
    let terminal = open_in(light(), &stage, ASKS, &[]);
    terminal.wait_until("the session to begin", has_begun).unwrap();
    say(&terminal, "go");
    terminal.wait_until("the mark", |screen| is_chosen(screen, "1 Yes")).unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("let a: u32 = 1;").unwrap();
    wait_for_the_end(&terminal);
    // The first frame may come before the terminal has said what its colors are.
    let seen = raw(&terminal);
    let told = seen.find("missing.rs").unwrap();
    let checked = readable(&seen[told..], (0x20, 0x24, 0x2c), (0xff, 0xff, 0xff));
    assert!(checked.len() >= 8, "only {checked:?} were seen");

    let dark = |terminal: &Terminal| raw(terminal).contains("48;2;14;16;21");
    assert!(!dark(&terminal));
    terminal.type_text("/theme ").unwrap();
    terminal.wait_for_marked("auto").unwrap();
    terminal.press(Key::Down).unwrap();
    terminal.wait_for_marked("dark").unwrap();
    terminal.wait_until("the dark ground", |_| dark(&terminal)).unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("dark, from now on").unwrap();
    assert_eq!(leave(terminal), 0);
    let again = open_in(light(), &stage, &[], &[]);
    again.wait_until("the session to begin", has_begun).unwrap();
    again.wait_until("the dark ground", |_| dark(&again)).unwrap();
}

type Color = (u8, u8, u8);

/// Every pair of colors that words are written in, each checked for the contrast of WCAG AA.
#[cfg(unix)]
fn readable(output: &str, text: Color, paper: Color) -> std::collections::BTreeSet<(Color, Color)> {
    let light = |color: Color| {
        let part = |value: u8| {
            let value = f64::from(value) / 255.0;
            if value <= 0.04045 { value / 12.92 } else { ((value + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * part(color.0) + 0.7152 * part(color.1) + 0.0722 * part(color.2)
    };
    let mut pairs = std::collections::BTreeSet::new();
    let (mut ink, mut behind) = (text, paper);
    for part in output.split('\x1b').skip(1) {
        let Some((code, words)) = part.strip_prefix('[').and_then(|part| part.split_once('m')) else {
            continue;
        };
        if !code.chars().all(|sign| sign.is_ascii_digit() || sign == ';') {
            continue;
        }
        let numbers: Vec<u8> = code.split(';').map(|number| number.parse().unwrap_or(0)).collect();
        (ink, behind) = (text, paper);
        for at in 0..numbers.len() {
            match numbers[at..] {
                [38, 2, r, g, b, ..] => ink = (r, g, b),
                [48, 2, r, g, b, ..] => behind = (r, g, b),
                _ => {}
            }
        }
        if words.chars().any(char::is_alphanumeric) {
            let (a, b) = (light(ink), light(behind));
            let contrast = (a.max(b) + 0.05) / (a.min(b) + 0.05);
            assert!(contrast >= 4.4, "{ink:?} on {behind:?} has only {contrast:.1}: {words:?}");
            pairs.insert((ink, behind));
        }
    }
    _ = (ink, behind);
    pairs
}

/// F-0644: a theme is a file of the person or of the project, those for OpenCode as they are. Each
/// changes the colors while it is only marked, and one that nobody could read is named.
#[tokio::test(flavor = "multi_thread")]
#[cfg(unix)]
async fn a_theme_of_ones_own_is_a_file() {
    let stage = Stage::new([]).await;
    let theme = |ground: &str, muted: &str| {
        json!({"$schema": "https://opencode.ai/theme.json", "defs": {"ground": ground, "words": "#e0e0f0"},
            "theme": {"background": "ground", "text": {"dark": "words", "light": "words"}, "textMuted": muted}})
        .to_string()
    };
    let write = |path: std::path::PathBuf, text: String| {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write(stage.home.path().join("blinkcode/themes/night.json"), theme("#101a2a", "#8890a8"));
    write(stage.home.path().join(".config/opencode/themes/forest.json"), theme("#0c1f14", "#88a890"));
    write(stage.project.path().join(".opencode/themes/fog.json"), theme("#303038", "#383840"));
    write(stage.project.path().join(".blinkcode/themes/broken.json"), theme("sky", "#888888"));
    let terminal = ready(&stage, &[]);
    let paints = |color: &str| raw(&terminal).contains(&format!("48;2;{color}"));
    terminal.type_text("/theme ").unwrap();
    for row in ["night", "forest", "yours, from OpenCode"] {
        terminal.wait_for(row).unwrap();
    }
    assert!(!paints("16;26;42") && !paints("12;31;20"));
    terminal.type_text("broken").unwrap();
    terminal.wait_for("ground is \"sky\"").unwrap();
    (0..6).for_each(|_| terminal.press(Key::Backspace).unwrap());
    // Marked and not chosen, and it is there already.
    terminal.type_text("forest").unwrap();
    terminal.wait_until("the colors of the forest", |_| paints("12;31;20")).unwrap();
    terminal.press(Key::Escape).unwrap();
    terminal.press(Key::Ctrl('u')).unwrap();

    say(&terminal, "/theme fog");
    wait_for_words(&terminal, "some words can't be read on their background: muted text (1.1");
    say(&terminal, "/theme broken");
    // The list says it too, so the command has to be gone first.
    let is_said = |screen: &str| screen.contains("broken can't be used") && !screen.marks("/theme broken");
    terminal.wait_until("why it can't be used", is_said).unwrap();
    say(&terminal, "/theme night");
    terminal.wait_for("night, from now on").unwrap();
    assert!(paints("16;26;42"));
    assert_eq!(leave(terminal), 0);

    let terminal = ready(&stage, &[]);
    let seen = raw(&terminal);
    assert!(seen.contains("48;2;16;26;42"), "the next start has it from the first frame on");
}

/// F-0651: the ready parts are chosen from a list, stand there at once and at the next start, and
/// `/statusline` with other words has the agent write a script, which reads the same JSON.
#[tokio::test(flavor = "multi_thread")]
async fn a_line_from_ready_parts_or_written_for_you() {
    let stage = Stage::new([Reply::text("One."), Reply::text("I wrote it.")]).await;
    let terminal = ready(&stage, &[]);
    say(&terminal, "hello");
    terminal.wait_for("One.").unwrap();
    wait_for_the_end(&terminal);
    let folder = stage.project.path().file_name().unwrap().to_str().unwrap();
    let foot = |screen: &str| screen.trim_end().lines().last().unwrap_or_default().trim().to_owned();
    say(&terminal, "/statusline");
    for part in ["turns", "folder"] {
        // The list is there again for the next part.
        terminal.wait_for("The Git branch").unwrap();
        terminal.type_text(part).unwrap();
        terminal.wait_for_marked(part).unwrap();
        terminal.press(Key::Enter).unwrap();
    }
    terminal.wait_for("✓ Short folder path").unwrap();
    terminal.press(Key::Escape).unwrap();
    terminal.press(Key::Ctrl('u')).unwrap();
    let both = format!("1 turn   {folder}");
    terminal.wait_until("both parts", |screen| foot(screen) == both).unwrap();

    say(&terminal, "/statusline the branch in yellow");
    terminal.wait_for("I wrote it.").unwrap();
    let told = last_text(&stage.asked()[1]);
    for part in ["the branch in yellow", "total_cost_usd", "status-line.", "settings.json"] {
        assert!(told.contains(part), "{part} is missing: {told}");
    }
    assert_eq!(leave(terminal), 0);

    let terminal = ready(&stage, &[]);
    let both = format!("0 turns   {folder}");
    terminal.wait_until("both parts again", |screen| foot(screen) == both).unwrap();
}
