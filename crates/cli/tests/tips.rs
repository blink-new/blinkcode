//! Tips in the real program: one comes while it works, and the next program knows that it was seen.
#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "a test that can't start its program should fail")]

mod support;

use blinkcode_testkit::{Key, Reply, Terminal, look::is_idle};
use serde_json::{Value, json};
use support::{person::*, *};

fn counted(stage: &Stage) -> Value {
    fn find(folder: &std::path::Path) -> Option<std::path::PathBuf> {
        let mut entries = std::fs::read_dir(folder).ok()?.flatten().map(|entry| entry.path());
        entries.find_map(|path| {
            if path.is_dir() { find(&path) } else { path.ends_with("tips.json").then_some(path) }
        })
    }
    let text = find(stage.home.path()).and_then(|file| std::fs::read_to_string(file).ok());
    text.and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
}

fn until(what: &str, is_so: impl Fn() -> bool) {
    let end = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while !is_so() {
        assert!(std::time::Instant::now() < end, "{what} never came");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

/// A command runs until the file `go` is there, and a message is sent into that.
async fn works(stage: &Stage) -> Terminal {
    let waits = "echo on > it; until [ -e go ]; do sleep 0.02; done";
    stage.model.push(Reply::tool_calls(&[("b", "Bash", json!({"command": waits}))]));
    let terminal = open(stage, &["--permission-mode", "acceptEdits", "--allowed-tools", "Bash"], &[]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    say(&terminal, "begin");
    terminal.wait_for("Run         echo").unwrap();
    say(&terminal, "use tabs");
    terminal
}

#[tokio::test(flavor = "multi_thread")]
async fn one_comes_while_it_works_and_is_counted() {
    let stage = Stage::new([]).await;
    // In the first answer of somebody's first session there is none, and the second session begins to count.
    let terminal = open(&stage, ASKS, &[]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    until("the first session", || counted(&stage)["sessions"] == 1);
    assert_eq!(leave(terminal), 0);

    let terminal = works(&stage).await;
    terminal.wait_for("keeps a message for after this turn").unwrap();
    until("its count", || counted(&stage)["tips"]["send-later"]["shown"] == 1);
    assert_eq!(counted(&stage)["tips"]["send-later"]["lastSession"], 2);
    // Whoever uses the key needs no word about it any more.
    terminal.type_text("and the docs").unwrap();
    std::thread::sleep(std::time::Duration::from_millis(300));
    terminal.press(Key::Tab).unwrap();
    until("that it is known", || counted(&stage)["tips"]["send-later"]["used"] == true);
}

#[tokio::test(flavor = "multi_thread")]
async fn own_ones_come_and_off_is_off() {
    for (tips, comes) in [
        (
            json!({"own": [{"text": "run just check before you push", "cooldownSessions": 0}], "label": "Team"}),
            true,
        ),
        (json!({"enabled": false, "own": [{"text": "run just check before you push"}]}), false),
    ] {
        let stage = Stage::new([]).await;
        let folder = stage.home.path().join("blinkcode");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("settings.json"), json!({"tips": tips}).to_string()).unwrap();
        // They have used this key before, so nothing of ours fits.
        for _ in 0..2 {
            let terminal = open(&stage, ASKS, &[]);
            terminal.wait_until("an empty prompt", is_idle).unwrap();
            until("the session", || counted(&stage)["sessions"].is_u64());
            assert_eq!(leave(terminal), 0);
        }
        stage.model.push(Reply::tool_calls(&[(
            "b",
            "Bash",
            json!({"command": "echo on > it; until [ -e go ]; do sleep 0.02; done"}),
        )]));
        let terminal = open(&stage, &["--permission-mode", "acceptEdits", "--allowed-tools", "Bash"], &[]);
        terminal.wait_until("an empty prompt", is_idle).unwrap();
        say(&terminal, "begin");
        terminal.wait_for("Run         echo").unwrap();
        if comes {
            let screen = terminal.wait_for("run just check before you push").unwrap();
            assert!(screen.contains("Team  "), "{screen}");
        } else {
            std::thread::sleep(std::time::Duration::from_secs(5));
            assert!(!terminal.screen().contains("just check"), "{}", terminal.screen());
        }
    }
}
