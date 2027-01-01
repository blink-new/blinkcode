//! `/config`: a page with what people change most, and `key=value` for the rest.
#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "a test that can't start its program should fail")]

mod support;

use blinkcode_testkit::{
    Key, Reply, Terminal,
    look::{Marks as _, is_idle},
};
use serde_json::Value;
use support::{person::*, *};

fn written(stage: &Stage) -> Value {
    let text = std::fs::read_to_string(stage.home.path().join("blinkcode/settings.json")).unwrap_or_default();
    serde_json::from_str(&text).unwrap_or_default()
}

/// Marks this row and presses Enter once it counts.
fn change(terminal: &Terminal, row: &str) {
    for _ in 0..8 {
        terminal.press(Key::Up).unwrap();
    }
    terminal.wait_for_marked("Model").unwrap();
    let marked = |screen: &str| screen.lines().find(|line| line.contains('›')).map(str::to_owned);
    for _ in 0..12 {
        let before = marked(&terminal.screen());
        if before.as_ref().is_some_and(|line| line.contains(row)) {
            break;
        }
        terminal.press(Key::Down).unwrap();
        terminal
            .wait_until("the next row", |screen| marked(screen).is_some_and(|line| Some(line) != before))
            .unwrap();
    }
    terminal.wait_for_marked(row).unwrap();
    // It has to be read before Enter does something to it.
    std::thread::sleep(std::time::Duration::from_millis(700));
    terminal.press(Key::Enter).unwrap();
}

/// F-0099: what people change most is changed on one page, and written to their own file.
#[tokio::test(flavor = "multi_thread")]
async fn settings_are_changed_on_one_page() {
    let stage = Stage::new([Reply::text("Hello.")]).await;
    let terminal = open(&stage, ASKS, &[]);
    terminal.resize(24, 80).unwrap();
    terminal.wait_for("Ask first").unwrap();
    say(&terminal, "/config");
    let screen = terminal.wait_for("key=value").unwrap();
    for name in [
        "Model",
        "Thinking",
        "Mode",
        "Theme",
        "View",
        "Notifications",
        "Mouse",
        "Language",
        "Answer style",
        "settings.json",
    ] {
        assert!(screen.contains(name), "{name} is not on it at 80x24: {screen}");
    }

    // One with few values goes to the next, and the page stays.
    change(&terminal, "Notifications");
    let screen = terminal
        .wait_until("bell only", |screen| {
            screen.lines().any(|row| row.contains("Notifications") && row.trim_end().ends_with("bell"))
        })
        .unwrap();
    assert!(screen.contains("Mouse"), "{screen}");
    assert_eq!(written(&stage)["screen"]["notify"], "bell");

    // One with a list opens that, and what is chosen there is for every session.
    change(&terminal, "Thinking");
    terminal.wait_for_marked("/effort").unwrap();
    terminal.type_text("low").unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_until("it is written", |_| written(&stage)["effort"] == "low").unwrap();
    let is_low = |screen: &str| screen.lines().any(|row| row.contains("Thinking") && row.contains("low"));
    terminal.wait_until("the page with the new value", is_low).unwrap();
    close_the_page(&terminal);
    say(&terminal, "hi");
    terminal.wait_for("Hello.").unwrap();
    assert!(stage.asked()[0].to_string().contains("\"low\""), "the running session has it too");
    assert_eq!(leave(terminal), 0);
}

/// The mode without questions isn't on the list of a session that began with questions. Typed by hand it is
/// refused and leaves nothing behind, or the next session would start with it.
#[tokio::test(flavor = "multi_thread")]
async fn what_the_list_does_not_have_is_neither_taken_nor_written() {
    let stage = Stage::new([]).await;
    let terminal = open(&stage, ASKS, &[]);
    terminal.wait_for("Ask first").unwrap();
    for (row, command, typed) in [("Mode ", "/mode", "bypass"), ("Thinking", "/effort", "enormous")] {
        say(&terminal, "/config");
        terminal.wait_for("key=value").unwrap();
        change(&terminal, row);
        terminal.wait_for_marked(command).unwrap();
        terminal.type_text(typed).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(300));
        terminal.press(Key::Enter).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(700));
        let screen = terminal.screen();
        assert_eq!(written(&stage), Value::Null, "{row}: {screen}");
        assert!(screen.contains("Ask first") && !screen.contains("from now on"), "{row}: {screen}");
        terminal.press(Key::Escape).unwrap();
        terminal.wait_for("key=value").unwrap();
        close_the_page(&terminal);
        // The start page of a Mac names `/model` as well.
        terminal
            .wait_until("the prompt is empty", |screen| is_idle(screen) && !screen.marks(command))
            .unwrap();
    }

    // One that is on it counts now, and is written.
    say(&terminal, "/config");
    terminal.wait_for("key=value").unwrap();
    change(&terminal, "Mode ");
    terminal.wait_for_marked("/mode").unwrap();
    terminal.type_text("accept").unwrap();
    std::thread::sleep(std::time::Duration::from_millis(300));
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("Accept edits on").unwrap();
    let is_written = |_: &str| written(&stage)["permissions"]["defaultMode"] == "accept-edits";
    terminal.wait_until("it is written", is_written).unwrap();
}

/// The same list opened by hand counts for new sessions as well.
#[tokio::test(flavor = "multi_thread")]
async fn a_choice_made_elsewhere_is_written_too() {
    let stage = Stage::new([Reply::text("Hello.")]).await;
    let terminal = open(&stage, ASKS, &[]);
    terminal.wait_for("Ask first").unwrap();
    say(&terminal, "/effort low");
    terminal.wait_until("it is written", |_| written(&stage)["effort"] == "low").unwrap();
    // What comes within a moment after Enter would be part of a paste.
    std::thread::sleep(std::time::Duration::from_millis(300));
    say(&terminal, "hi");
    terminal.wait_for("Hello.").unwrap();
    assert!(stage.asked()[0].to_string().contains("\"low\""));
    assert_eq!(leave(terminal), 0);
}

/// Whoever types the name and the value means it. The answer says what it does from now on, also when the company
/// doesn't let it.
#[tokio::test(flavor = "multi_thread")]
async fn full_access_for_every_session_is_said_in_plain_words() {
    let stage = Stage::new([]).await;
    let company = stage.home.path().join("company");
    std::fs::create_dir_all(&company).unwrap();
    let says = |words: &str| {
        let terminal = open(&stage, ASKS, &[("BLINKCODE_TEST_SYSTEM_FOLDER", company.to_str().unwrap())]);
        terminal.wait_for("Ask first").unwrap();
        say(&terminal, "/config permissions.defaultMode=bypass");
        wait_for_words(&terminal, words);
        assert_eq!(written(&stage)["permissions"]["defaultMode"], "bypass");
        assert!(terminal.screen().contains("Ask first"), "not this one: {}", terminal.screen());
        assert_eq!(leave(terminal), 0);
    };
    says("Every new session starts with full access");
    std::fs::write(company.join("managed.json"), r#"{"policy": {"deniedModes": ["bypass"]}}"#).unwrap();
    says("Saved, but this permission mode is refused by your company");
}

/// F-0100: any setting by its name. What isn't one or can't be is refused, with what is possible.
#[tokio::test(flavor = "multi_thread")]
async fn any_setting_is_changed_by_its_name() {
    let stage = Stage::new([]).await;
    let terminal = open(&stage, ASKS, &[]);
    terminal.wait_for("Ask first").unwrap();
    for (typed, said) in [
        ("/config screen.proseWidth=70", "screen.proseWidth is 70 · applies now"),
        ("/config screen.notify=loud", "It can be auto, bell, desktop, off"),
        ("/config screen.notifi=bell", "Did you mean screen.notify?"),
        ("/config screen.proseWidth=unset", "screen.proseWidth is unset"),
    ] {
        say(&terminal, typed);
        wait_for_words(&terminal, said);
        std::thread::sleep(std::time::Duration::from_millis(300));
    }
    assert_eq!(written(&stage)["screen"]["proseWidth"], Value::Null);
}
