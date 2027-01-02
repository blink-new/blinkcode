//! What the person has set for a session: a new one goes on with it, and an earlier one has its own.

#![allow(clippy::unwrap_used, reason = "a test that can't see its screen should fail")]

mod support;

use blinkcode_testkit::{
    Key, Reply, Terminal,
    look::{Marks, has_begun, is_chosen, is_idle, is_over},
};
use serde_json::json;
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
    terminal.wait_for("kimi-k3.2-flash  thinking low").unwrap();
    wait_for_words(&terminal, "Thinking low, also for new sessions");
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
        terminal.wait_for("kimi-k3.2-flash  thinking low").unwrap();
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
    wait_for_words(&terminal, "This is a copy, called");
    wait_for_model(&terminal, "kimi-k3.2-flash");
    terminal.wait_for("Accept edits on").unwrap();
    asks(&terminal, "fourth", "Four.");
    assert_eq!(stage.asked().pop().unwrap()["model"], KIMI);
    assert_eq!(leave(terminal), 0);
}

/// 4S1: the file keeps a long text apart from its line. What somebody wrote and what they were answered is there in
/// full all the same, and a prompt that comes back into the line is sent with its end.
#[tokio::test(flavor = "multi_thread")]
async fn long_words_are_whole_when_a_session_goes_on() {
    let answer: String = (0..400).map(|n| format!("- row {n:03} of a long answer\n")).collect();
    let lines: String = (0..400).map(|n| format!("line {n:03} of what was pasted\n")).collect();
    let stage = stage(&[&answer, "Again."]).await;
    let terminal = open(&stage, ASKS, &[]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    terminal.type_text("What is this? ").unwrap();
    terminal.paste(&lines).unwrap();
    terminal.wait_for("[pasted 400 lines]").unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("row 399 of a long answer").unwrap();
    assert_eq!(leave(terminal), 0);

    let terminal = open(&stage, &["--continue"], &[]);
    terminal.wait_for("row 399 of a long answer").unwrap();
    terminal.press(Key::Escape).unwrap();
    terminal.wait_for("esc again return").unwrap();
    terminal.press(Key::Escape).unwrap();
    terminal.wait_for("Go back to before a prompt").unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_until("the choices", |screen| is_chosen(screen, "1 Go back to there")).unwrap();
    assert!(!terminal.screen().contains("<pasted>"), "nobody wrote that mark\n{}", terminal.screen());
    terminal.type_text("1").unwrap();
    terminal.wait_until("its end in the prompt", |screen| screen.contains("line 399")).unwrap();
    let screen = terminal.wait_for("The conversation went back").unwrap();
    assert!(!screen.contains("0 files"), "{screen}");
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("Again.").unwrap();
    let said = last_text(&stage.asked()[1]);
    assert!(
        said.contains("What is this?") && said.contains(lines.trim_end()),
        "{}",
        &said[said.len() - 200..]
    );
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
    terminal.wait_for("kimi-k3.2-flash  thinking low").unwrap();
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
        terminal.wait_for("kimi-k3.2-flash  thinking low").unwrap();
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

/// Nobody waits for the next session before they write on. Each letter is there, in its place, wherever in the change it
/// was pressed: while the copy is made, while the terminal goes from one to the other, and before the first frame.
#[tokio::test(flavor = "multi_thread")]
async fn what_is_typed_while_the_session_changes_is_kept() {
    for command in ["/fork", "/clear", "/resume first"] {
        for pause in [2, 12] {
            let stage = stage(&["One.", "Two."]).await;
            let terminal = open(&stage, ASKS, &[]);
            terminal.wait_until("the session to begin", has_begun).unwrap();
            asks(&terminal, "first", "One.");
            say(&terminal, command);
            // In one piece with what follows, Enter would be a line break in a paste.
            std::thread::sleep(std::time::Duration::from_millis(40));
            let words: String = (10..30).map(|number| format!("{number} ")).collect();
            for letter in words.chars() {
                terminal.type_text(&letter.to_string()).unwrap();
                std::thread::sleep(std::time::Duration::from_millis(pause));
            }
            let in_one = |text: &str| text.split_whitespace().collect::<String>();
            let is_whole =
                |screen: &str| in_one(screen).contains(&in_one(&words)) && !screen.contains(command);
            let seen = terminal.wait_until("all that was typed", is_whole);
            assert!(seen.is_ok(), "{command}, a letter each {pause} ms: {}", seen.unwrap_err());
            terminal.press(Key::Ctrl('c')).unwrap();
        }
    }
}

/// Enter that comes before the next session does. What it would have sent went to the one that was left, and was lost.
/// It goes along, and waits for Enter there.
#[tokio::test(flavor = "multi_thread")]
async fn a_prompt_sent_before_the_next_session_is_there_goes_along() {
    for command in ["/fork", "/clear", "/resume first"] {
        for pause in [0, 15, 30, 45] {
            let stage = stage(&["One.", "Two."]).await;
            let terminal = open(&stage, ASKS, &[]);
            terminal.wait_until("the session to begin", has_begun).unwrap();
            asks(&terminal, "first", "One.");
            say(&terminal, command);
            let wait = |ms| std::thread::sleep(std::time::Duration::from_millis(ms));
            // In one piece with what follows, Enter would be a line break in a paste.
            terminal.wait_until("the command to be taken", |screen| !screen.contains(command)).unwrap();
            terminal.type_text("my next words").unwrap();
            wait(pause);
            terminal.press(Key::Enter).unwrap();
            let is_next = |screen: &str| screen.contains("my next words") && !screen.contains(command);
            let seen = terminal.wait_until("the words in the next session", is_next);
            assert!(seen.is_ok(), "{command}, Enter after {pause} ms: {}", seen.unwrap_err());
            // Whether that Enter still came in time or not, the words are there. One more can fall into the change as well:
            // it sends nothing and says so, as somebody reads who then presses it again.
            for _ in 0..2 {
                if stage.asked().len() == 1 {
                    terminal.press(Key::Enter).unwrap();
                }
                let began = std::time::Instant::now();
                while began.elapsed().as_secs() < 5 && !terminal.screen().contains("Two.") {
                    wait(20);
                }
            }
            terminal.wait_for("Two.").unwrap();
            terminal.press(Key::Ctrl('c')).unwrap();
        }
    }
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
    wait_for_words(&terminal, "This is a copy, called");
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

/// 4S2: whoever left a session in a stricter mode comes back in that one, however full access came to be the start. The
/// first call of the first turn asks already.
struct Left<'a> {
    /// How the session is begun, and with which mode in the settings.
    begins: (&'a [&'a str], &'a str),
    /// Whether the person goes from full access to asking there. Else it asks from its start.
    changes: bool,
    /// The same for the way back. Without `-c` it is `/resume` from another session.
    comes_back: (&'a [&'a str], &'a str),
}

const FULL: &str = "--dangerously-skip-permissions";
const BACK: &[&str] = &["-c", "write it"];

async fn still_asks(Left { begins: (begins, settings), changes, comes_back: (comes_back, later) }: Left<'_>) {
    let mode = |mode: &str| json!({"permissions": {"defaultMode": mode}}).to_string();
    let stage = stage(&["One."]).await;
    let file = stage.home.path().join("blinkcode/settings.json");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, mode(settings)).unwrap();
    let terminal = open(&stage, begins, &[]);
    terminal.wait_until("the session to begin", has_begun).unwrap();
    if changes {
        terminal.wait_for("Full access on").unwrap();
        say(&terminal, "/mode default");
    }
    terminal.wait_for("Ask first on").unwrap();
    asks(&terminal, "first", "One.");
    say(&terminal, "/rename shop");
    terminal.wait_for("“shop” now").unwrap();
    assert_eq!(leave(terminal), 0);

    std::fs::write(&file, mode(later)).unwrap();
    let write = json!({"file_path": "ran.txt", "content": "x"});
    stage.model.push(Reply::tool_calls(&[("w", "Write", write)]));
    stage.model.push(Reply::text("Two."));
    let terminal = open(&stage, comes_back, &[]);
    if comes_back.len() == 1 {
        // From a session with full access on the screen into the one that asks.
        terminal.wait_for("Full access on").unwrap();
        terminal.wait_until("the session to begin", has_begun).unwrap();
        say(&terminal, "/resume shop");
        terminal.wait_for("Ask first, as in that session").unwrap();
        say(&terminal, "write it");
    }
    let is_asked = |screen: &str| is_chosen(screen, "1 Yes");
    let screen = terminal.wait_until("a question", is_asked).unwrap();
    assert!(screen.contains("ran.txt"), "{screen}");
    assert!(!stage.project.path().join("ran.txt").exists(), "it was written without a yes");
    terminal.press(Key::Escape).unwrap();
    let screen = terminal.wait_for("Ask first on").unwrap();
    assert!(!screen.contains("Full access on"), "{screen}");
    assert_eq!(leave(terminal), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn full_access_of_an_earlier_command_line_is_over() {
    still_asks(Left { begins: (&[FULL], "default"), changes: true, comes_back: (BACK, "default") }).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn full_access_in_the_settings_is_not_for_a_session_that_asks() {
    still_asks(Left { begins: (&[], "bypass"), changes: true, comes_back: (BACK, "bypass") }).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn full_access_on_the_screen_is_not_for_a_session_that_asks() {
    still_asks(Left { begins: (&[FULL], "default"), changes: true, comes_back: (&[FULL], "default") }).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_that_always_asked_still_does() {
    still_asks(Left { begins: (&[], "default"), changes: false, comes_back: (BACK, "bypass") }).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_that_asks_by_its_command_line_still_does() {
    let begins = (&["--permission-mode", "default"][..], "bypass");
    still_asks(Left { begins, changes: false, comes_back: (BACK, "bypass") }).await;
}

/// A new session doesn't take full access along either, once the settings don't give it any more.
#[tokio::test(flavor = "multi_thread")]
async fn a_new_session_has_no_full_access_that_nothing_gives_it() {
    let stage = stage(&["One."]).await;
    let file = stage.home.path().join("blinkcode/settings.json");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, r#"{"permissions": {"defaultMode": "bypass"}}"#).unwrap();
    let terminal = open(&stage, &[], &[]);
    terminal.wait_until("the session to begin", has_begun).unwrap();
    for (command, mode) in [("/mode default", "Ask first on"), ("/mode bypass", "Full access on")] {
        say(&terminal, command);
        terminal.wait_for(mode).unwrap();
    }
    asks(&terminal, "first", "One.");
    std::fs::write(&file, r#"{"permissions": {"defaultMode": "default"}}"#).unwrap();
    goes(&terminal, "/clear", "One.");
    let screen = terminal.wait_for("Ask first on").unwrap();
    assert!(!screen.contains("Full access on"), "{screen}");
    assert_eq!(leave(terminal), 0);
}

/// The other way round nothing is taken from anybody: what the command line says holds, and it is what the session was
/// left in for the next time.
#[tokio::test(flavor = "multi_thread")]
async fn the_command_line_is_what_a_session_was_left_in() {
    let stage = stage(&["One."]).await;
    let file = stage.home.path().join("blinkcode/settings.json");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, r#"{"permissions": {"defaultMode": "default"}}"#).unwrap();
    let terminal = open(&stage, &[], &[]);
    terminal.wait_until("the session to begin", has_begun).unwrap();
    terminal.press(Key::ShiftTab).unwrap();
    terminal.wait_for("Accept edits on").unwrap();
    asks(&terminal, "first", "One.");
    assert_eq!(leave(terminal), 0);
    for (arguments, mode) in [
        (&["-c", "--dangerously-skip-permissions"][..], "Full access on"),
        (&["-c"], "Ask first on"),
        (&["-c", "--permission-mode", "plan"], "Plan mode on"),
        (&["-c"], "Plan mode on"),
    ] {
        let terminal = open(&stage, arguments, &[]);
        terminal.wait_for("One.").unwrap();
        terminal.wait_for(mode).unwrap();
        terminal.wait_until("the session to begin", has_begun).unwrap();
        assert!(terminal.screen().contains(mode), "{arguments:?}: {}", terminal.screen());
        assert_eq!(leave(terminal), 0);
    }
}

/// Long thoughts, and long answers of other agents, stay in the file of a session that goes on. They are there in full
/// as soon as somebody looks at them or searches them.
#[tokio::test(flavor = "multi_thread")]
async fn what_few_people_read_is_whole_when_they_do() {
    use blinkcode_protocol::{EventBody, Message, Part, Role};
    let long = |what: &str| -> String { (0..400).map(|n| format!("- {what} row {n:03}\n")).collect() };
    let stage = stage(&[]).await;
    let store = blinkcode_store::Store::open(stage.home.path().join("blinkcode/data")).unwrap();
    let cwd = stage.project.path().to_owned();
    let session = store.create(blinkcode_store::NewSession { cwd, id: None, title: None }).unwrap();
    let add = |agent: Option<&str>, body: EventBody| drop(session.append(agent, body).unwrap());
    let said = |thought: String, answer: String| {
        let parts = vec![Part::Reasoning { text: thought, opaque: None }, Part::Text { text: answer }];
        EventBody::MessageAdded { message: Message { role: Role::Assistant, parts } }
    };
    add(None, EventBody::MessageAdded { message: Message::user("Ask the scout.") });
    let (id, name, model) = ("a1".to_owned(), "scout".to_owned(), "test/model".to_owned());
    let task = "Look around".to_owned();
    add(None, EventBody::AgentStarted { id, name, model, task, kind: None, folder: None });
    add(Some("a1"), said(long("what the scout thought"), long("what the scout saw")));
    let (id, summary) = ("a1".to_owned(), "All seen.".to_owned());
    add(None, EventBody::AgentFinished { id, ok: true, summary, cut_off: false, stopped: false });
    add(None, said(long("what was thought"), "The scout is back.".into()));
    drop(session);

    let terminal = open(&stage, &["--continue"], &[]);
    terminal.wait_for("The scout is back.").unwrap();
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    terminal.type_text("/view verbose").unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("what was thought row 399").unwrap();
    terminal.press(Key::Ctrl('t')).unwrap();
    terminal.wait_for("scout").unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("what the scout saw row 399").unwrap();
    terminal.press(Key::Ctrl('o')).unwrap();
    terminal.wait_for("/ search").unwrap();
    terminal.type_text("/").unwrap();
    terminal.wait_for("close search").unwrap();
    terminal.type_text("scout thought row 398").unwrap();
    terminal.wait_for("1 of 1").unwrap();
    terminal.press(Key::Enter).unwrap();
    assert!(terminal.screen().contains("what the scout thought row 398"), "{}", terminal.screen());
    terminal.press(Key::Escape).unwrap();
    assert_eq!(leave(terminal), 0);
}

/// The file with the long words is cut while the session is open. What was left of them says so, and the session goes
/// on: a text in the middle of it can't be read any more, and nothing else is different.
#[tokio::test(flavor = "multi_thread")]
async fn long_words_that_are_gone_say_so() {
    use blinkcode_protocol::{EventBody, Message, Part, Role};
    let thought: String = (0..1_000).map(|n| format!("- thought row {n:03}\n")).collect();
    let stage = stage(&["Still here."]).await;
    let data = stage.home.path().join("blinkcode/data");
    let store = blinkcode_store::Store::open(&data).unwrap();
    let cwd = stage.project.path().to_owned();
    let session = store.create(blinkcode_store::NewSession { cwd, id: None, title: None }).unwrap();
    let _ = session.append(None, EventBody::MessageAdded { message: Message::user("Think.") }).unwrap();
    let parts =
        vec![Part::Reasoning { text: thought, opaque: None }, Part::Text { text: "I have thought.".into() }];
    let message = Message { role: Role::Assistant, parts };
    let _ = session.append(None, EventBody::MessageAdded { message }).unwrap();
    let id = session.id().to_string();
    drop(session);
    let terminal = open(&stage, &["--continue"], &[]);
    terminal.wait_for("I have thought.").unwrap();
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    let mut folders = vec![data];
    let mut cut = 0;
    while let Some(folder) = folders.pop() {
        for path in std::fs::read_dir(folder).unwrap().flatten().map(|entry| entry.path()) {
            if path.is_dir() {
                folders.push(path);
            } else if path.to_string_lossy().contains(&id) && path.extension().is_some_and(|end| end == "big")
            {
                std::fs::File::options().write(true).open(path).unwrap().set_len(10).unwrap();
                cut += 1;
            }
        }
    }
    assert_eq!(cut, 1, "the file with the long words");
    terminal.type_text("/view verbose").unwrap();
    terminal.press(Key::Enter).unwrap();
    let screen = terminal.wait_for("left out here. The session's file has it.").unwrap();
    assert!(screen.contains("I have thought."), "{screen}");
    say(&terminal, "And now?");
    terminal.wait_for("Still here.").unwrap();
    assert_eq!(leave(terminal), 0);
}

/// Saved as a file, a session has all its words, also those that the screen hasn't read.
#[tokio::test(flavor = "multi_thread")]
async fn an_exported_session_has_its_long_words() {
    use blinkcode_protocol::{EventBody, Message, Part, Role};
    let long = |what: &str| -> String { (0..1_000).map(|n| format!("- {what} row {n:03}\n")).collect() };
    let stage = stage(&[]).await;
    let store = blinkcode_store::Store::open(stage.home.path().join("blinkcode/data")).unwrap();
    let cwd = stage.project.path().to_owned();
    let session = store.create(blinkcode_store::NewSession { cwd, id: None, title: None }).unwrap();
    let _ = session.append(None, EventBody::MessageAdded { message: Message::user(long("pasted")) }).unwrap();
    let parts = vec![
        Part::Reasoning { text: long("thought"), opaque: None },
        Part::Text { text: format!("{}\nThat is all.", long("answered")) },
    ];
    let message = Message { role: Role::Assistant, parts };
    let _ = session.append(None, EventBody::MessageAdded { message }).unwrap();
    drop(session);
    let terminal = open(&stage, &["--continue"], &[]);
    terminal.wait_for("That is all.").unwrap();
    for file in ["all.md", "all.json"] {
        say(&terminal, &format!("/export {file}"));
        terminal.wait_for(&format!("Saved to {file}")).unwrap();
        let saved = stage.read(file);
        for words in ["pasted row 000", "pasted row 999", "answered row 999", "That is all."] {
            assert!(saved.contains(words), "{words} is missing in {file}");
        }
    }
    assert!(stage.read("all.json").contains("thought row 999"), "the JSON has the thoughts as well");
    assert_eq!(leave(terminal), 0);
}

/// Whoever chooses another session while an answer runs wants to be there. The work here stops as with Esc, the chosen one
/// opens, and what was stopped is in the list like any other. The same with a name and for a new session. A name that
/// nobody has stops nothing.
#[tokio::test(flavor = "multi_thread")]
async fn a_choice_stops_the_work_here_and_opens_the_other_one() {
    for way in ["/sessions ", "/resume first", "/new"] {
        let stage = stage(&["One."]).await;
        assert_eq!(stage.run(&["-p", "first", "--name", "first"]).await.code, Some(0));
        stage.model.push(Reply::text("It never ends").hangs_after(1));
        let terminal = open(&stage, ASKS, &[]);
        terminal.wait_until("the session to begin", has_begun).unwrap();
        say(&terminal, "work for ever");
        terminal.wait_until("the answer to run", |screen| screen.contains("esc stop")).unwrap();
        stage.until_asked(2).await;

        say(&terminal, "/resume nobody has this");
        let screen = terminal.wait_for("No session is called “nobody has this”").unwrap();
        assert!(screen.contains("esc stop"), "nothing stops for a name that leads nowhere: {screen}");

        terminal.type_text(way).unwrap();
        if way.ends_with(' ') {
            let is_there =
                |screen: &str| screen.marks("first") && screen.contains("enter stop here and open");
            terminal.wait_until("the list, with what Enter does", is_there).unwrap();
        } else {
            // In one piece with the words, Enter would be a part of a paste.
            std::thread::sleep(std::time::Duration::from_millis(60));
        }
        terminal.press(Key::Enter).unwrap();
        let is_there = |screen: &str| {
            let says = if way == "/new" { is_idle(screen) } else { screen.contains("One.") };
            says && !screen.contains("work for ever") && !screen.contains("esc stop")
        };
        terminal.wait_until("the chosen session", is_there).unwrap();

        stage.model.push(Reply::text("Two."));
        say(&terminal, "second");
        terminal.wait_for("Two.").unwrap();
        assert!(!stage.asked().last().unwrap().to_string().contains("work for ever"), "{way}");
        terminal.type_text("/resume ").unwrap();
        terminal.wait_for("work for ever").unwrap();
        terminal.press(Key::Escape).unwrap();
        assert_eq!(leave(terminal), 0, "{way}");
    }
}
