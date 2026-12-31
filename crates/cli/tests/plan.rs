//! The plan of the agent in the real program: read, changed, answered, and found again.

#![allow(clippy::unwrap_used, reason = "a test that can't start its program should fail")]

mod support;

use blinkcode_testkit::{
    Key, Reply, Terminal,
    look::{has_choice, is_chosen, is_idle},
};
use serde_json::{Value, json};
use support::{person::*, *};

fn propose(id: &str, plan: &str) -> Reply {
    Reply::tool_calls(&[(id, "ExitPlanMode", json!({"plan": plan}))])
}

/// Its first yes is marked, and a key counts now.
fn takes_a_yes(terminal: &Terminal) {
    let is_marked = |screen: &str| is_chosen(screen, "1 ");
    terminal.wait_until("the plan to take a yes", is_marked).unwrap();
}

/// The newest result of a call that this request brings to the model.
fn result_in(request: &Value) -> String {
    let messages = request["messages"].as_array().unwrap();
    text_of(messages.iter().rfind(|message| message["role"] == "tool").unwrap())
}

fn turn_ends(terminal: &Terminal) {
    terminal.wait_until("the turn to end", |screen| !screen.contains("esc stop")).unwrap();
}

/// F-0558, AGENT-243, AGENT-245: words are a remark and no yes, the mode changes with the yes, and
/// to the one that was chosen.
#[tokio::test(flavor = "multi_thread")]
async fn a_plan_is_read_sent_back_and_approved() {
    let stage = Stage::new([]).await;
    let path = stage.write("a.txt", "one\n");
    stage.model.push(Reply::tool_calls(&[("r", "Read", json!({"file_path": path}))]));
    stage.model.push(propose("p1", "# Rename the table\n\n1. Change `a.txt`."));
    stage.model.push(propose("p2", "# Rename the table\n\n1. Change `a.txt`.\n2. Keep the old name."));
    let edit = json!({"file_path": path, "old_string": "one", "new_string": "two"});
    stage.model.push(Reply::tool_calls(&[("e", "Edit", edit)]));
    stage.model.push(Reply::text("Renamed."));
    let terminal = open(&stage, &["--permission-mode", "plan"], &[]);
    terminal.wait_for("Plan mode").unwrap();
    say(&terminal, "rename the table");
    terminal.wait_for("1. Change a.txt.").unwrap();
    takes_a_yes(&terminal);
    terminal.type_text("looks good, but keep the old name").unwrap();
    let screen = terminal
        .wait_until("the choice", |screen| has_choice(screen, "3 looks good, but keep the old name"))
        .unwrap();
    assert!(screen.contains("Plan mode"), "words approve nothing: {screen}");
    terminal.press(Key::Enter).unwrap();

    terminal.wait_for("2. Keep the old name.").unwrap();
    assert!(last_text(stage.asked().last().unwrap()).contains("looks good, but keep the old name"));
    takes_a_yes(&terminal);
    terminal.press(Key::Down).unwrap();
    let screen = terminal.wait_until("the mark", |screen| is_chosen(screen, "2 ")).unwrap();
    assert!(screen.contains("Plan mode"), "the mode waits for the yes: {screen}");
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("Renamed.").unwrap();
    terminal.wait_for("Accept edits").unwrap();
    turn_ends(&terminal);
    assert_eq!(stage.read("a.txt"), "two\n", "without another question");

    say(&terminal, "/plan");
    terminal.wait_for("2. Keep the old name.").unwrap();
    assert_eq!(leave(terminal), 0);
}

/// Esc to think about it, words, and a yes: each plan stays in the conversation to be read as a whole, also when the
/// session goes on another day. Nothing about a plan has "failed", for the person or for the model.
#[tokio::test(flavor = "multi_thread")]
#[cfg_attr(target_os = "macos", ignore = "an Esc is lost there now and then, and that is being repaired")]
async fn a_plan_stays_to_be_read_whatever_was_said_to_it() {
    let stage = Stage::new([
        propose("p1", "# Rename the table\n\n1. Change `a.txt`.\n2. Rename it everywhere."),
        propose("p2", "# Keep the table\n\n1. Add a view."),
        propose("p3", "# Leave it alone\n\n1. Write down why."),
        Reply::text("Done it."),
    ])
    .await;
    let id = "0198f0a0-0000-7000-8000-000000000003";
    let terminal = open(&stage, &["--permission-mode", "plan", "--session-id", id], &[]);
    terminal.resize(70, 100).unwrap();
    terminal.wait_for("Plan mode").unwrap();
    say(&terminal, "rename the table");
    terminal.wait_for("2. Rename it everywhere.").unwrap();
    takes_a_yes(&terminal);
    terminal.press(Key::Escape).unwrap();
    terminal.wait_for("What should be different?").unwrap();
    terminal.press(Key::Escape).unwrap();
    terminal.wait_for("Stopped after").unwrap();
    turn_ends(&terminal);
    let screen = terminal.screen();
    for shown in ["1. Change a.txt.", "2. Rename it everywhere.", "not approved", "Plan mode is still on"] {
        assert!(screen.contains(shown), "{shown} is missing: {screen}");
    }
    assert!(!screen.contains("failed") && !screen.contains("partly run"), "{screen}");
    say(&terminal, "/plan");
    let screen = terminal.wait_for("The last plan, not approved").unwrap();
    assert!(screen.contains("2. Rename it everywhere."), "{screen}");
    terminal.press(Key::Escape).unwrap();
    terminal.wait_until("the page to close", |screen| !screen.contains("The last plan")).unwrap();

    say(&terminal, "think again");
    terminal.wait_for("1. Add a view.").unwrap();
    let told = result_in(stage.asked().last().unwrap());
    assert!(told.contains("did not approve") && !told.contains("partly run"), "{told}");
    takes_a_yes(&terminal);
    terminal.type_text("no view please").unwrap();
    terminal.wait_until("the words", |screen| has_choice(screen, "3 no view please")).unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("1. Write down why.").unwrap();
    takes_a_yes(&terminal);
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("Done it.").unwrap();
    turn_ends(&terminal);
    let all = |screen: &str| {
        for shown in
            ["2. Rename it everywhere.", "1. Add a view.", "no view please", "1. Write down why.", "Done it."]
        {
            assert!(screen.contains(shown), "{shown} is missing: {screen}");
        }
        assert!(!screen.contains("failed"), "{screen}");
    };
    all(&terminal.screen());
    assert_eq!(leave(terminal), 0);

    let terminal = open(&stage, &["--resume", id], &[]);
    terminal.resize(70, 100).unwrap();
    terminal.wait_for("Done it.").unwrap();
    all(&terminal.wait_until("an empty prompt", is_idle).unwrap());
    assert_eq!(leave(terminal), 0);
}

/// A plan that is longer than the window isn't approved by somebody who only presses Enter.
#[tokio::test(flavor = "multi_thread")]
#[cfg_attr(target_os = "macos", ignore = "an Esc is lost there now and then, and that is being repaired")]
async fn a_long_plan_needs_to_be_read_and_esc_approves_nothing() {
    let plan: String = (1..=80).map(|n| format!("{n}. Step number {n}.\n")).collect();
    let stage = Stage::new([propose("p1", &plan), Reply::text("What else?")]).await;
    let terminal = open(&stage, &["--permission-mode", "plan"], &[]);
    terminal.resize(24, 60).unwrap();
    terminal.wait_for("Plan mode").unwrap();
    say(&terminal, "do it");
    terminal.wait_for("Step number 1.").unwrap();
    let first = terminal.wait_for("enter reads on").unwrap();
    assert!(!first.contains("Step number 80."), "{first}");
    // As fast as somebody who doesn't look.
    for _ in 0..40 {
        terminal.press(Key::Enter).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(40));
    }
    assert_eq!(stage.asked().len(), 1, "nothing was approved: {}", terminal.screen());
    // One page for each key, and the next one only when it is there: keys that are still on their
    // way would come between the end of the plan and what is pressed there.
    // The clock in the last row changes too, so only the steps count.
    let steps = |screen: &str| -> Vec<String> {
        screen.lines().filter(|row| row.contains("Step number")).map(str::to_owned).collect()
    };
    let mut screen = terminal.screen();
    while !screen.contains("Step number 80.") {
        let before = steps(&screen);
        terminal.press(Key::PageDown).unwrap();
        screen = terminal.wait_until("the next page", |screen| steps(screen) != before).unwrap();
    }
    takes_a_yes(&terminal);

    terminal.press(Key::Escape).unwrap();
    terminal.wait_for("What should be different?").unwrap();
    assert_eq!(stage.asked().len(), 1);
    terminal.press(Key::Escape).unwrap();
    terminal.wait_for("Plan mode is still on").unwrap();
    turn_ends(&terminal);
    assert!(terminal.screen().contains("Plan mode"), "{}", terminal.screen());
    // A small window has no room to say that it works, and leaving waits for the end of that.
    terminal.resize(40, 100).unwrap();
    say(&terminal, "in two steps please");
    terminal.wait_for("What else?").unwrap();
    assert_eq!(leave(terminal), 0);
}

/// F-0620: a change made in the editor is what the model gets, also after the session goes on.
#[tokio::test(flavor = "multi_thread")]
#[cfg(unix)]
async fn a_plan_is_changed_in_the_editor_and_found_again() {
    use std::os::unix::fs::PermissionsExt;
    let stage = Stage::new([propose("p1", "1. Drop the table."), Reply::text("I kept it.")]).await;
    let editor = stage.home.path().join("editor");
    std::fs::write(&editor, "#!/bin/sh\nprintf '1. Keep the table.\\n' > \"$1\"\n").unwrap();
    std::fs::set_permissions(&editor, std::fs::Permissions::from_mode(0o755)).unwrap();
    let id = "0198f0a0-0000-7000-8000-000000000001";
    let editor = editor.to_str().unwrap();
    let args = ["--permission-mode", "plan", "--session-id", id];
    let terminal = open(&stage, &args, &[("EDITOR", editor), ("VISUAL", "")]);
    terminal.wait_for("Plan mode").unwrap();
    say(&terminal, "clean up");
    terminal.wait_for("1. Drop the table.").unwrap();
    takes_a_yes(&terminal);
    terminal.press(Key::Ctrl('g')).unwrap();
    let screen = terminal.wait_for("changed by you").unwrap();
    assert!(screen.contains("1. Keep the table."), "{screen}");
    takes_a_yes(&terminal);
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("I kept it.").unwrap();
    terminal.wait_for("Ask first").unwrap();
    let told = last_text(stage.asked().last().unwrap());
    assert!(told.contains("changed the plan") && told.contains("1. Keep the table."), "{told}");
    turn_ends(&terminal);
    assert_eq!(leave(terminal), 0);

    let terminal = open(&stage, &["--resume", id], &[]);
    terminal.wait_for("I kept it.").unwrap();
    say(&terminal, "/plan");
    terminal.wait_for("1. Keep the table.").unwrap();
    assert_eq!(leave(terminal), 0);
}

/// The program is killed while the plan waits, so its file has no end. Nobody listens to a yes any
/// more and nothing works any more, and that is how the session comes back.
#[tokio::test(flavor = "multi_thread")]
async fn a_plan_nobody_answered_is_not_asked_about_again() {
    let stage = Stage::new([propose("p1", "1. Change it."), Reply::text("Where were we?")]).await;
    let id = "0198f0a0-0000-7000-8000-000000000002";
    let terminal = open(&stage, &["--permission-mode", "plan", "--session-id", id], &[]);
    terminal.wait_for("Plan mode").unwrap();
    say(&terminal, "change it");
    terminal.wait_for("Yes, and ask before each change").unwrap();
    #[cfg(unix)]
    {
        let id = terminal.process_id().unwrap().to_string();
        assert!(std::process::Command::new("kill").args(["-9", &id]).status().unwrap().success());
    }
    drop(terminal);

    let terminal = open(&stage, &["--permission-mode", "plan", "--resume", id], &[]);
    terminal.wait_for_marked("change it").unwrap();
    let screen = terminal.wait_until("an empty prompt", is_idle).unwrap();
    assert!(!screen.contains("Yes, and ask"), "{screen}");
    assert!(screen.contains("1. Change it.") && screen.contains("not approved"), "{screen}");
    say(&terminal, "hello");
    terminal.wait_for("Where were we?").unwrap();
    let told = result_in(stage.asked().last().unwrap());
    assert!(told.contains("Nothing was run") && !told.contains("partly run"), "{told}");
    assert_eq!(leave(terminal), 0);
}

/// A mode that is not allowed is offered nowhere.
#[tokio::test(flavor = "multi_thread")]
async fn a_forbidden_mode_is_not_offered() {
    let stage = Stage::new([propose("p1", "1. Change it."), Reply::text("Changed.")]).await;
    let company = stage.home.path().join("company");
    std::fs::create_dir_all(&company).unwrap();
    std::fs::write(company.join("managed.json"), r#"{"policy": {"deniedModes": ["accept-edits"]}}"#).unwrap();
    let company = company.to_str().unwrap();
    let terminal = open(&stage, &["--permission-mode", "plan"], &[("BLINKCODE_TEST_SYSTEM_FOLDER", company)]);
    terminal.wait_for("Plan mode").unwrap();
    say(&terminal, "change it");
    let screen = terminal.wait_for("Yes, and ask before each change").unwrap();
    assert!(!screen.contains("without asking"), "{screen}");
    takes_a_yes(&terminal);
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("Changed.").unwrap();
    terminal.wait_for("Ask first").unwrap();
    turn_ends(&terminal);
    terminal.type_text("/mode ").unwrap();
    let screen = terminal.wait_for("plan").unwrap();
    assert!(!screen.contains("accept-edits"), "{screen}");
    terminal.press(Key::Ctrl('u')).unwrap();
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    // Shift+Tab leaves it out too: after asking first come the plans.
    terminal.send(b"\x1b[Z").unwrap();
    terminal.wait_for("Plan mode").unwrap();
    assert_eq!(leave(terminal), 0);
}

/// Without a screen, in plain lines, a plan doesn't wait for ever either.
#[tokio::test(flavor = "multi_thread")]
async fn a_plan_in_plain_lines() {
    let stage =
        Stage::new([propose("p1", "1. Change it."), propose("p2", "1. Test it."), Reply::text("Done it.")])
            .await;
    let terminal = open(&stage, &["--plain", "--permission-mode", "plan"], &[]);
    terminal.wait_for("/help lists the commands").unwrap();
    let line = |words: &str| {
        terminal.type_text(words).unwrap();
        terminal.press(Key::Enter).unwrap();
    };
    line("change it");
    terminal.wait_for("Type 1 for: Yes, and ask before each change.").unwrap();
    std::thread::sleep(std::time::Duration::from_millis(1_100));
    line("test it first");
    terminal.wait_for("1. Test it.").unwrap();
    assert!(last_text(stage.asked().last().unwrap()).contains("test it first"));
    std::thread::sleep(std::time::Duration::from_millis(1_100));
    line("1");
    terminal.wait_for("Done it.").unwrap();
}

/// F-0367: `planModel` thinks, and after the yes the usual model works. Without a person there is no
/// yes, and the result names who answered.
#[tokio::test(flavor = "multi_thread")]
async fn a_strong_model_plans_and_a_cheaper_one_works() {
    let stage = Stage::new([propose("p1", "1. Do it."), Reply::text("It is done.")]).await;
    stage.has_models(&[(MODEL, 200_000), ("test/strong", 200_000)]);
    let folder = stage.home.path().join("blinkcode");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("settings.json"), json!({"planModel": "test/strong"}).to_string()).unwrap();
    let terminal = open(&stage, &["--permission-mode", "plan"], &[]);
    wait_for_model(&terminal, "strong");
    say(&terminal, "think");
    terminal.wait_for("1. Do it.").unwrap();
    takes_a_yes(&terminal);
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("It is done.").unwrap();
    wait_for_model(&terminal, "model");
    turn_ends(&terminal);
    let models = |stage: &Stage| -> Vec<String> {
        stage.asked().iter().map(|body| body["model"].as_str().unwrap().to_owned()).collect()
    };
    assert_eq!(models(&stage), ["test/strong", MODEL]);
    assert_eq!(leave(terminal), 0);

    stage.model.push(Reply::text("A plan."));
    let ended = stage.run(&["-p", "think", "--permission-mode", "plan", "--output-format", "json"]).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    let used = ended.result()["modelUsage"].as_object().unwrap().keys().cloned().collect::<Vec<_>>();
    assert_eq!(used, ["test/strong"]);
}
