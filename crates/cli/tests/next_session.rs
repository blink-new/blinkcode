//! What the person has set for a session: a new one goes on with it, and an earlier one has its own.

#![allow(clippy::unwrap_used, reason = "a test that can't see its screen should fail")]

mod support;

use blinkcode_testkit::{
    Key, Reply, Terminal,
    look::{has_begun, is_idle, is_over},
};
use support::{person::*, *};

const GLM: &str = "zai/glm-5.4";
const KIMI: &str = "moonshotai/kimi-k3.2-flash";
const DEEPSEEK: &str = "deepseek/deepseek-v4.1-flash-1214";

async fn stage(answers: &[&str]) -> Stage {
    let stage = Stage::new(answers.iter().map(|answer| Reply::text(answer))).await;
    stage.has_models(&[(DEEPSEEK, 200_000), (GLM, 200_000), (KIMI, 200_000)]);
    stage
}

fn asks(terminal: &Terminal, prompt: &str, answer: &str) {
    say(terminal, prompt);
    // Until then nobody can go to another session.
    terminal.wait_until("the turn to end", |screen| is_over(screen, answer)).unwrap();
}

/// Into another session, which begins without what was said before.
fn goes(terminal: &Terminal, command: &str, gone: &str) {
    say(terminal, command);
    terminal.wait_until("another session", |screen| !screen.contains(gone) && is_idle(screen)).unwrap();
}

/// 2F2, 2K4: the model, how long it thinks, the mode, and all that was changed on the screen are what the person has
/// chosen, and not what the program began with.
#[tokio::test(flavor = "multi_thread")]
async fn a_new_session_goes_on_with_what_was_chosen() {
    let stage = stage(&["One.", "Two.", "Three."]).await;
    let themes = stage.home.path().join("blinkcode/themes");
    std::fs::create_dir_all(&themes).unwrap();
    let sea = r##"{"theme": {"background": "#101a2a", "text": "#e0e8f0", "textMuted": "#8890a8"}}"##;
    std::fs::write(themes.join("sea.json"), sea).unwrap();
    let terminal = open(&stage, ASKS, &[]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    say(&terminal, "/model kimi");
    wait_for_model(&terminal, "kimi-k3.2-flash");
    say(&terminal, "/effort low");
    terminal.wait_for("kimi-k3.2-flash  low").unwrap();
    terminal.press(Key::ShiftTab).unwrap();
    terminal.wait_for("Accept edits on").unwrap();
    say(&terminal, "/view verbose");
    terminal.wait_for("verbose, from now on").unwrap();
    // One of the person's own, which the program hasn't read at its start.
    say(&terminal, "/theme sea");
    terminal.wait_for("sea, from now on").unwrap();
    say(&terminal, "/steps");
    terminal.wait_for("Steps will appear here").unwrap();
    asks(&terminal, "first", "One.");

    for (command, gone, prompt, answer) in
        [("/clear", "One.", "second", "Two."), ("/new", "Two.", "third", "Three.")]
    {
        goes(&terminal, command, gone);
        wait_for_model(&terminal, "kimi-k3.2-flash");
        terminal.wait_for("kimi-k3.2-flash  low").unwrap();
        terminal.wait_for("Accept edits on").unwrap();
        asks(&terminal, prompt, answer);
        let sent = stage.asked().pop().unwrap();
        assert_eq!(
            (&sent["model"], &sent["reasoning"]["effort"]),
            (&KIMI.into(), &"low".into()),
            "{command}"
        );
    }
    say(&terminal, "/config");
    let has = |screen: &str, name: &str, value: &str| {
        screen.lines().any(|row| row.trim_start_matches([' ', '›']).starts_with(name) && row.contains(value))
    };
    let has_both = |screen: &str| has(screen, "View", "verbose") && has(screen, "Theme", "sea");
    terminal.wait_until("the view and the theme on the page of the settings", has_both).unwrap();
    assert!(!terminal.screen().contains("There is no theme"), "{}", terminal.screen());
    terminal.press(Key::Escape).unwrap();
    // They are shown already, so the same command takes them away and says nothing.
    say(&terminal, "/steps");
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    assert!(!terminal.screen().contains("Steps will appear here"), "{}", terminal.screen());
    assert_eq!(leave(terminal), 0);
}

/// Full access stays where the program was started with it, and is one key away there. Nowhere else.
#[tokio::test(flavor = "multi_thread")]
async fn full_access_follows_the_start_of_the_program() {
    let stage = stage(&["One.", "Two."]).await;
    let terminal = open(&stage, &["--dangerously-skip-permissions"], &[]);
    terminal.wait_for("Full access on").unwrap();
    asks(&terminal, "first", "One.");
    goes(&terminal, "/clear", "One.");
    terminal.wait_until("the session to begin", has_begun).unwrap();
    terminal.wait_for("Full access on").unwrap();
    terminal.press(Key::ShiftTab).unwrap();
    terminal.wait_for("Ask first on").unwrap();
    asks(&terminal, "second", "Two.");
    goes(&terminal, "/clear", "Two.");
    terminal.wait_until("the session to begin", has_begun).unwrap();
    terminal.wait_for("Ask first on").unwrap();
    for mode in ["Accept edits on", "Plan mode on", "Auto mode on", "Full access on"] {
        terminal.press(Key::ShiftTab).unwrap();
        terminal.wait_for(mode).unwrap();
    }
    assert_eq!(leave(terminal), 0);
}

/// An earlier session has what was chosen in it, and so has a copy.
#[tokio::test(flavor = "multi_thread")]
async fn an_earlier_session_has_its_own() {
    let stage = stage(&["One.", "Two.", "Three.", "Four."]).await;
    let terminal = open(&stage, ASKS, &[]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    say(&terminal, "/model kimi");
    wait_for_model(&terminal, "kimi-k3.2-flash");
    terminal.press(Key::ShiftTab).unwrap();
    terminal.wait_for("Accept edits on").unwrap();
    asks(&terminal, "first", "One.");
    goes(&terminal, "/clear", "One.");
    say(&terminal, "/model glm");
    wait_for_model(&terminal, "glm-5.4");
    terminal.press(Key::ShiftTab).unwrap();
    terminal.wait_for("Plan mode on").unwrap();
    asks(&terminal, "second", "Two.");

    terminal.type_text("/resume first").unwrap();
    terminal.wait_for_marked("/resume first").unwrap();
    goes(&terminal, "", "Two.");
    terminal.wait_for("One.").unwrap();
    wait_for_model(&terminal, "kimi-k3.2-flash");
    terminal.wait_for("Accept edits on").unwrap();
    asks(&terminal, "third", "Three.");
    assert_eq!(stage.asked().pop().unwrap()["model"], KIMI);

    say(&terminal, "/fork");
    std::thread::sleep(std::time::Duration::from_millis(500));
    wait_for_model(&terminal, "kimi-k3.2-flash");
    terminal.wait_for("Accept edits on").unwrap();
    asks(&terminal, "fourth", "Four.");
    assert_eq!(stage.asked().pop().unwrap()["model"], KIMI);
    assert_eq!(leave(terminal), 0);
}
