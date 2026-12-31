//! What the person has set for a session: a new one goes on with it, and an earlier one has its own.

#![allow(clippy::unwrap_used, reason = "a test that can't see its screen should fail")]

mod support;

use blinkcode_testkit::{
    Key, Reply, Terminal,
    look::{has_begun, is_idle},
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
    terminal.wait_for(answer).unwrap();
    terminal.wait_until("the turn to end", |screen| !screen.contains("esc stop")).unwrap();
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

/// 2F2a: from the shell it is the same as `/resume`. What stands on the command line goes before it, and full access is
/// for the session that was started with it.
#[tokio::test(flavor = "multi_thread")]
async fn from_the_shell_a_session_has_its_own_as_well() {
    let stage = stage(&["One.", "Two.", "Three.", "Four."]).await;
    let settings = stage.home.path().join("blinkcode/settings.json");
    std::fs::create_dir_all(settings.parent().unwrap()).unwrap();
    std::fs::write(&settings, r#"{"permissions": {"defaultMode": "default"}}"#).unwrap();
    let terminal = open(&stage, &[], &[]);
    terminal.wait_until("the session to begin", has_begun).unwrap();
    say(&terminal, "/model kimi");
    wait_for_model(&terminal, "kimi-k3.2-flash");
    say(&terminal, "/effort low");
    terminal.wait_for("kimi-k3.2-flash  low").unwrap();
    [Key::ShiftTab, Key::ShiftTab].iter().for_each(|key| terminal.press(*key).unwrap());
    terminal.wait_for("Plan mode on").unwrap();
    asks(&terminal, "first", "One.");
    say(&terminal, "/rename shop");
    terminal.wait_for("“shop” now").unwrap();
    assert_eq!(leave(terminal), 0);

    for (arguments, words, answer) in
        [(&["--continue"][..], "second", "Two."), (&["--resume", "shop"][..], "third", "Three.")]
    {
        let terminal = open(&stage, arguments, &[]);
        terminal.wait_for("Plan mode on").unwrap();
        terminal.wait_for("Plan mode, as in that session").unwrap();
        terminal.wait_for("kimi-k3.2-flash  low").unwrap();
        asks(&terminal, words, answer);
        let sent = stage.asked().pop().unwrap();
        assert_eq!((&sent["model"], &sent["reasoning"]["effort"]), (&KIMI.into(), &"low".into()), "{words}");
        assert_eq!(leave(terminal), 0);
    }

    let terminal = open(&stage, &["-c", "--model", GLM, "--permission-mode", "acceptEdits"], &[]);
    terminal.wait_for("Accept edits on").unwrap();
    wait_for_model(&terminal, "glm-5.4");
    asks(&terminal, "fourth", "Four.");
    assert_eq!(stage.asked().pop().unwrap()["model"], GLM);
    assert!(!terminal.screen().contains("as in that session"), "{}", terminal.screen());
    assert_eq!(leave(terminal), 0);

    let terminal = open(&stage, &["--dangerously-skip-permissions"], &[]);
    terminal.wait_for("Full access on").unwrap();
    assert_eq!(leave(terminal), 0);
}

/// 2F2c: another mode than the one on the screen is said, whichever of the two is the stricter one.
#[tokio::test(flavor = "multi_thread")]
async fn another_mode_is_said_when_a_session_comes_back() {
    let stage = stage(&["One.", "Two."]).await;
    let terminal = open(&stage, ASKS, &[]);
    terminal.wait_until("the session to begin", has_begun).unwrap();
    terminal.press(Key::ShiftTab).unwrap();
    terminal.wait_for("Accept edits on").unwrap();
    asks(&terminal, "first", "One.");
    goes(&terminal, "/clear", "One.");
    terminal.wait_until("the session to begin", has_begun).unwrap();
    terminal.wait_for("Accept edits on").unwrap();
    terminal.press(Key::ShiftTab).unwrap();
    terminal.wait_for("Plan mode on").unwrap();
    asks(&terminal, "second", "Two.");
    terminal.type_text("/resume first").unwrap();
    terminal.wait_for_marked("/resume first").unwrap();
    goes(&terminal, "", "Two.");
    terminal.wait_for("Accept edits, as in that session").unwrap();
    terminal.wait_for("Accept edits on").unwrap();
    // A copy of it has the same one, so there is nothing to say.
    say(&terminal, "/fork");
    std::thread::sleep(std::time::Duration::from_millis(500));
    let screen = terminal.wait_for("Accept edits on").unwrap();
    assert!(!screen.contains("as in that session"), "{screen}");
    assert_eq!(leave(terminal), 0);
}

/// 2F2b: a model that is refused is no choice any more, so it is said once and not at every new session.
#[tokio::test(flavor = "multi_thread")]
async fn a_refused_model_is_said_once() {
    let stage = stage(&["One.", "Two.", "Three."]).await;
    let company = tempfile::tempdir().unwrap();
    let rules = company.path().join("managed.json");
    std::fs::write(&rules, "{}").unwrap();
    let there = [("BLINKCODE_POLICY", company.path().to_str().unwrap())];
    let terminal = open(&stage, ASKS, &there);
    terminal.wait_until("the session to begin", has_begun).unwrap();
    say(&terminal, "/model kimi");
    wait_for_model(&terminal, "kimi-k3.2-flash");
    asks(&terminal, "first", "One.");
    std::fs::write(&rules, r#"{"policy": {"deniedModels": ["moonshotai/*"]}}"#).unwrap();
    goes(&terminal, "/clear", "One.");
    terminal.wait_for("The model stays as it was.").unwrap();
    asks(&terminal, "second", "Two.");
    assert_ne!(stage.asked().pop().unwrap()["model"], KIMI);
    goes(&terminal, "/clear", "Two.");
    asks(&terminal, "third", "Three.");
    assert!(!terminal.screen().contains("The model stays"), "{}", terminal.screen());
    assert_eq!(leave(terminal), 0);
}
