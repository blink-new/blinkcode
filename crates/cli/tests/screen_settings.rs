//! A person at the screen who looks at settings, notes and what a project brings, and changes them.
#![allow(clippy::unwrap_used, reason = "a test that can't start its program should fail")]

mod support;

use std::path::PathBuf;

use blinkcode_testkit::{Key, Reply};
use serde_json::{Value, json};
use support::{person::*, *};

fn mine(stage: &Stage, name: &str) -> PathBuf {
    name.split('/').fold(stage.home.path().join("blinkcode"), |path, part| path.join(part))
}

fn put(stage: &Stage, name: &str, text: &str) -> PathBuf {
    let path = mine(stage, name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, text).unwrap();
    path
}

fn settings(stage: &Stage) -> Value {
    serde_json::from_str(&std::fs::read_to_string(mine(stage, "settings.json")).unwrap()).unwrap()
}

fn ready(stage: &Stage) -> blinkcode_testkit::Terminal {
    let terminal = open(stage, &[], &[]);
    terminal.wait_for("/ commands").unwrap();
    terminal
}

/// F-0100: a setting is found by a word of its name, its values are offered, and the choice is in
/// the person's file and counts at once. A wrong value is refused with what is possible.
#[tokio::test(flavor = "multi_thread")]
async fn a_setting_is_found_and_changed() {
    let stage = Stage::new([Reply::text("Hi.")]).await;
    let terminal = ready(&stage);
    terminal.type_text("/config ").unwrap();
    // What people change most comes first, and the rest is a word away.
    let screen = terminal.wait_for("permissions.defaultMode").unwrap();
    assert!(!screen.contains("smallModel"), "{screen}");
    terminal.type_text("small").unwrap();
    terminal.wait_for("A cheaper model for titles").unwrap();
    (0..5).for_each(|_| terminal.press(Key::Backspace).unwrap());
    terminal.type_text("effort").unwrap();
    terminal.wait_for("How hard the model thinks").unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for_marked("/config effort=").unwrap();
    terminal.wait_for("medium").unwrap();
    terminal.type_text("hi").unwrap();
    terminal.wait_for_marked("/config effort=hi").unwrap();
    terminal.wait_until("only high to be left", |screen| !screen.contains("medium")).unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("effort is high · applies now").unwrap();
    assert_eq!(settings(&stage)["effort"], "high");
    say(&terminal, "hello");
    terminal.wait_for("Hi.").unwrap();
    assert!(stage.asked()[0].to_string().contains("\"high\""), "the next request has it");
    terminal.wait_until("the turn to end", |screen| !screen.contains("esc to stop")).unwrap();

    say(&terminal, "/config effort=huge");
    terminal.wait_for("effort can't be huge. It can be off, minimal, low").unwrap();
    assert_eq!(settings(&stage)["effort"], "high", "nothing was written");
    say(&terminal, "/config effort=unset");
    terminal.wait_for("effort is unset").unwrap();
    assert_eq!(settings(&stage)["effort"], Value::Null);
    assert_eq!(leave(terminal), 0);
}

/// F-0099: a setting that three files set names all three, and which one counts.
#[tokio::test(flavor = "multi_thread")]
async fn a_setting_says_where_it_comes_from() {
    let stage = Stage::new([]).await;
    put(&stage, "settings.json", r#"{"language": "german"}"#);
    stage.write(".blinkcode/settings.json", "{\n\"language\": \"french\"}");
    stage.write(".blinkcode/settings.local.json", "{\n\n\"language\": \"welsh\"}");
    let terminal = ready(&stage);
    say(&terminal, "/config language");
    terminal.wait_for_marked("/config language=").unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("Overridden").unwrap();
    let screen = terminal.screen();
    let row = |word: &str| {
        screen.lines().find(|line| line.contains(word)).unwrap_or_else(|| panic!("{word}: {screen}"))
    };
    assert!(row("welsh").contains("Counts") && row("french").contains("Overridden"), "{screen}");
    assert!(row("german").contains("Overridden"), "{screen}");
    assert_eq!(leave(terminal), 0);
}

/// F-0123: every file that was read is listed, one opens in the person's editor, and with notes off
/// none is read or written.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn instructions_and_notes_are_listed_opened_and_switched_off() {
    let stage = Stage::new([]).await;
    put(&stage, "AGENTS.md", "words of the person");
    stage.write("AGENTS.md", "words of the project @more.md");
    stage.write("more.md", "more words");
    let save = json!({"action": "save", "about": "person", "note": "We like tea"});
    stage.model.push(Reply::tool_calls(&[("c1", "Notes", save.clone())]));
    stage.model.push(Reply::text("Saved."));
    stage.run(&["-p", "go", "--permission-mode", "bypass"]).await;

    let editor = stage.home.path().join("editor.sh");
    std::fs::write(&editor, "#!/bin/sh\necho \"edited by hand\" >> \"$1\"\n").unwrap();
    std::fs::set_permissions(&editor, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let terminal = open(&stage, &[], &[("EDITOR", editor.to_str().unwrap())]);
    terminal.wait_for("/ commands").unwrap();
    say(&terminal, "/memory");
    terminal.wait_for("What it reads").unwrap();
    let screen = terminal.screen();
    for part in ["~/blinkcode/AGENTS.md", "more.md", "/MEMORY.md", "We like tea", "tokens"] {
        assert!(screen.contains(part), "{part} in {screen}");
    }
    terminal.press(Key::Escape).unwrap();
    terminal.wait_until("the page to close", |screen| !screen.contains("What it reads")).unwrap();
    terminal.type_text("/memory more").unwrap();
    terminal.wait_for_marked("/memory more").unwrap();
    terminal.wait_until("only that file", |screen| !screen.contains("Keep and read no notes")).unwrap();
    terminal.press(Key::Enter).unwrap();
    until(|| stage.read("more.md").contains("edited by hand"));
    terminal.wait_for("/ commands").unwrap();

    say(&terminal, "/memory off");
    terminal.wait_for("Notes are off, from now on").unwrap();
    assert_eq!(settings(&stage)["memory"]["enabled"], false);
    stage.model.push(Reply::tool_calls(&[(
        "c1",
        "Notes",
        json!({"action": "read", "about": "person", "note": "x"}),
    )]));
    stage.model.push(Reply::text("Off."));
    say(&terminal, "what do I like?");
    terminal.wait_for("Off.").unwrap();
    assert!(last_text(stage.asked().last().unwrap()).contains("Notes are switched off"));
    terminal.wait_until("the turn to end", |screen| !screen.contains("esc to stop")).unwrap();
    assert_eq!(leave(terminal), 0);
    stage.model.push(Reply::text("Hi."));
    stage.run(&["-p", "hi"]).await;
    let asked = stage.asked().pop().unwrap().to_string();
    assert!(!asked.contains("We like tea") && !asked.contains("\"Notes\""), "{asked}");
}

/// Waits for something the screen doesn't show.
fn until(done: impl Fn() -> bool) {
    let start = std::time::Instant::now();
    while !done() {
        assert!(start.elapsed() < std::time::Duration::from_secs(15), "it never happened");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// F-0108: a script that changed since the yes doesn't run. The person sees the old and the new
/// text, and after their yes it runs again.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_changed_script_waits_and_shows_the_difference() {
    let stage = Stage::new([]).await;
    let hook = json!([{"hooks": [{"type": "command", "command": "sh check.sh"}]}]);
    stage.write(".blinkcode/settings.json", &json!({"hooks": {"UserPromptSubmit": hook}}).to_string());
    stage.write("check.sh", "# old words\necho one >> ran\n");
    let runs = async || {
        stage.model.push(Reply::text("Hi."));
        stage.run(&["-p", "hi"]).await;
        std::fs::read_to_string(stage.project.path().join("ran")).unwrap_or_default()
    };
    let agree = |parts: &[&str]| {
        let terminal = ready(&stage);
        terminal.wait_for("1 item from this project is off until you trust it").unwrap();
        say(&terminal, "/trust");
        terminal.wait_for("Trust it from now on").unwrap();
        terminal.wait_for("enter").unwrap();
        let screen = terminal.screen();
        for part in parts {
            assert!(screen.contains(part), "{part} in {screen}");
        }
        terminal.type_text("y").unwrap();
        terminal.wait_for("Trusted").unwrap();
        assert_eq!(leave(terminal), 0);
    };
    assert_eq!(runs().await, "");
    agree(&["sh check.sh", "+  echo one"]);
    assert_eq!(runs().await, "one\n");
    stage.write("check.sh", "# new words\necho two >> ran\n");
    assert_eq!(runs().await, "one\n", "nobody has looked at it");
    agree(&["changed since you trusted it", "−  echo one", "+  echo two"]);
    assert_eq!(runs().await, "one\ntwo\n");
}

/// F-0113: a file outside the project that its instructions import is asked about once.
#[tokio::test(flavor = "multi_thread")]
async fn an_import_from_outside_asks_once() {
    let stage = Stage::new([]).await;
    let outside = tempfile::tempdir().unwrap();
    let file = outside.path().canonicalize().unwrap().join("shared.md").display().to_string();
    // Windows writes a true path with a mark that nobody types.
    let file = file.trim_start_matches(r"\\?\");
    std::fs::write(file, "words from outside").unwrap();
    stage.write("AGENTS.md", &format!("Ours. @{file}"));
    let told = async || {
        stage.model.push(Reply::text("Hi."));
        stage.run(&["-p", "hi"]).await;
        stage.asked().pop().unwrap().to_string()
    };
    assert!(!told().await.contains("words from outside"));
    let terminal = ready(&stage);
    terminal.wait_for("is off").unwrap();
    say(&terminal, "/trust");
    terminal.wait_for("shared.md").unwrap();
    terminal.wait_for("enter").unwrap();
    terminal.type_text("y").unwrap();
    terminal.wait_for("Trusted").unwrap();
    assert_eq!(leave(terminal), 0);
    assert!(told().await.contains("words from outside"));
    let terminal = ready(&stage);
    say(&terminal, "/trust");
    terminal.wait_for("Nothing in this project is waiting for your trust").unwrap();
    assert_eq!(leave(terminal), 0);
}

/// F-0116: the screen names a file that was cut, as the model is told it.
#[tokio::test(flavor = "multi_thread")]
async fn the_screen_says_that_a_file_was_cut() {
    let stage = Stage::new([Reply::text("Hi.")]).await;
    stage.write("AGENTS.md", &"One of many rules.\n".repeat(9000));
    let terminal = ready(&stage);
    terminal.wait_for("Only the first").unwrap();
    assert!(terminal.screen().contains("AGENTS.md"), "{}", terminal.screen());
    say(&terminal, "hi");
    terminal.wait_for("Hi.").unwrap();
    assert!(stage.asked()[0].to_string().contains("Read the file for the rest"));
    terminal.wait_until("the turn to end", |screen| !screen.contains("esc to stop")).unwrap();
    assert_eq!(leave(terminal), 0);
}

/// F-0120: `/init` gives the model the real commands of the project. A file that isn't there is
/// written, and one that is there changes only after the person saw how.
#[tokio::test(flavor = "multi_thread")]
async fn a_first_agents_file_is_made_and_a_present_one_improved() {
    let stage = Stage::new([]).await;
    let path = stage.project.path().join("AGENTS.md");
    stage.write("package.json", r#"{"scripts": {"build": "tsc -b", "test": "vitest run"}}"#);
    stage.write("pnpm-lock.yaml", "");
    let first = "Build: pnpm run build\nTest: pnpm run test\n";
    stage.model.push(Reply::tool_calls(&[("c1", "Write", json!({"file_path": path, "content": first}))]));
    stage.model.push(Reply::text("Written."));
    let terminal = ready(&stage);
    say(&terminal, "/init the api matters most");
    terminal.wait_for("AGENTS.md?").unwrap();
    assert!(!path.exists());
    let asked = stage.asked()[0].to_string();
    for part in [
        "`pnpm run build` runs `tsc -b`",
        "`pnpm run test` runs `vitest run`",
        "There is none yet",
        "the api matters most",
    ] {
        assert!(asked.contains(part), "{part} in {asked}");
    }
    terminal.wait_for("enter").unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("Written.").unwrap();
    assert_eq!(stage.read("AGENTS.md"), first);
    terminal.wait_until("the turn to end", |screen| !screen.contains("esc to stop")).unwrap();

    let edit =
        json!({"file_path": path, "old_string": "pnpm run test", "new_string": "pnpm vitest run a.test.ts"});
    stage.model.push(Reply::tool_calls(&[("c1", "Read", json!({"file_path": path}))]));
    stage.model.push(Reply::tool_calls(&[("c2", "Edit", edit)]));
    stage.model.push(Reply::text("As it was."));
    say(&terminal, "/init");
    terminal.wait_for("Change AGENTS.md?").unwrap();
    terminal.wait_for("+  Test: pnpm vitest run a.test.ts").unwrap();
    assert!(stage.asked()[2].to_string().contains("AGENTS.md already"));
    assert_eq!(stage.read("AGENTS.md"), first, "not before the yes");
    terminal.wait_for("enter").unwrap();
    terminal.press(Key::Escape).unwrap();
    // Escape says no to the call, and pressed a little later it stops the turn as well.
    let is_over = |screen: &str| screen.contains("As it was.") || screen.contains("Stopped after");
    terminal.wait_until("the turn to end", is_over).unwrap();
    assert!(!terminal.screen().contains("every coding agent reads first"), "{}", terminal.screen());
    assert_eq!(stage.read("AGENTS.md"), first, "and not after a no");
    assert_eq!(leave(terminal), 0);
}

/// F-0161: `/output-style` lists the ways to write, and the next request has the chosen one. The
/// tools stay as they are.
#[tokio::test(flavor = "multi_thread")]
async fn another_way_to_write_is_chosen_from_a_list() {
    let stage = Stage::new([Reply::text("one"), Reply::text("two")]).await;
    let terminal = ready(&stage);
    say(&terminal, "first");
    terminal.wait_for("one").unwrap();
    terminal.wait_until("the turn to end", |screen| !screen.contains("esc to stop")).unwrap();
    terminal.type_text("/output-style ").unwrap();
    terminal.wait_for("As Blink Code writes by itself   in use").unwrap();
    assert!(terminal.screen().contains("explanatory") && terminal.screen().contains("learning"));
    terminal.type_text("expl").unwrap();
    terminal.wait_for_marked("/output-style expl").unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("It writes as explanatory from your next message").unwrap();
    say(&terminal, "second");
    terminal.wait_for("two").unwrap();
    let asked = stage.asked();
    assert!(!asked[0].to_string().contains("Teach while you work"));
    assert!(asked[1].to_string().contains("Teach while you work"));
    assert_eq!(asked[0]["tools"], asked[1]["tools"]);
    assert_eq!(leave(terminal), 0);
}

/// F-0164: a company's line is on the first screen, and can't do anything to the terminal.
#[tokio::test(flavor = "multi_thread")]
async fn a_company_says_something_at_the_start() {
    let stage = Stage::new([]).await;
    let company = json!({"announcements": ["Ask #tools for help\u{1b}[2J\u{7}"]});
    let file = put(&stage, "company/managed.json", &company.to_string());
    let folder = file.parent().unwrap().to_str().unwrap();
    let terminal = open(&stage, &[], &[("BLINKCODE_TEST_SYSTEM_FOLDER", folder)]);
    terminal.wait_for("Ask #tools for help").unwrap();
    terminal.wait_for("/ commands").unwrap();
    assert!(terminal.screen().contains("/ commands"), "the screen was not cleared");
    assert_eq!(leave(terminal), 0);
}
