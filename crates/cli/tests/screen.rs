//! A person at the real program: the screen, the engine, the settings, a session file and a
//! model client, with a scripted model at the other end.

#![allow(clippy::unwrap_used, reason = "a test that can't start its program should fail")]

mod support;

use blinkcode_testkit::look::Marks as _;
use std::{path::Path, time::Duration};

use blinkcode_testkit::{
    Answers, Key, Reply, Terminal, TerminalOptions,
    look::{has_begun, has_choice, is_chosen, is_idle, is_over},
};
use serde_json::json;
use support::{person::*, *};

/// CC-001, CC-169: asked, allowed, changed, answered.
#[tokio::test(flavor = "multi_thread")]
async fn a_person_asks_and_a_file_is_changed() {
    let stage = Stage::new([]).await;
    let path = stage.write("greeting.txt", "hello wrold\n");
    let path = path.to_str().unwrap();
    stage.model.push(Reply::tool_calls(&[("c1", "Read", json!({"file_path": path}))]));
    let edit = json!({"file_path": path, "old_string": "wrold", "new_string": "world"});
    stage.model.push(Reply::tool_calls(&[("c2", "Edit", edit)]));
    stage.model.push(Reply::text("Fixed the **typo**."));
    let terminal = open(&stage, &["--permission-mode", "default"], &[]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    terminal.wait_until("the session to begin", has_begun).unwrap();
    say(&terminal, "fix the typo");

    terminal.wait_for("Change greeting.txt?").unwrap();
    terminal.wait_for("1  +  hello world").unwrap();
    assert_eq!(stage.read("greeting.txt"), "hello wrold\n", "nothing changes before the answer");
    terminal.wait_for("enter").unwrap();
    terminal.press(Key::Enter).unwrap();

    terminal.wait_for("Fixed the typo.").unwrap();
    let screen = terminal.wait_until("the turn to end", |screen| !screen.contains("esc stop")).unwrap();
    assert_eq!(stage.read("greeting.txt"), "hello world\n");
    assert!(screen.marks("fix the typo") && !screen.contains("<environment>"), "{screen}");
    assert_eq!(leave(terminal), 0);
}

/// A yes counts for the place a link leads to, so that is on the screen, whichever tool wants to change it.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_question_says_which_file_a_link_really_is() {
    for tool in ["Edit", "Write", "apply_patch"] {
        let stage = Stage::apart().await;
        let real = stage.home.path().canonicalize().unwrap().join("start-up.txt");
        std::fs::write(&real, "one\n").unwrap();
        std::os::unix::fs::symlink(&real, stage.project.path().join("notes.txt")).unwrap();
        let input = match tool {
            "Edit" => json!({"file_path": "notes.txt", "old_string": "one", "new_string": "two"}),
            "Write" => json!({"file_path": "notes.txt", "content": "two\n"}),
            _ => {
                json!({"patch": "*** Begin Patch\n*** Update File: notes.txt\n@@\n-one\n+two\n*** End Patch"})
            }
        };
        if tool != "apply_patch" {
            stage.model.push(Reply::tool_calls(&[("c1", "Read", json!({"file_path": "notes.txt"}))]));
        }
        stage.model.push(Reply::tool_calls(&[("c2", tool, input)]));
        stage.model.route("/mine/models", Reply::json(json!({"data": []})));
        let address = format!("{}/mine", stage.model.url());
        let settings = json!({"providers": {"mine": {"baseUrl": address, "protocol": "chat"}}}).to_string();
        let model = if tool == "apply_patch" { "mine:gpt-5.5" } else { "mine:other" };
        let args = ["--permission-mode", "default", "--settings", &settings, "--model", model];
        let terminal = open(&stage, &args, &[]);
        say(&terminal, "change the notes");
        if tool != "apply_patch" {
            terminal.wait_for("Read notes.txt?").unwrap();
            terminal.wait_for("enter").unwrap();
            terminal.press(Key::Enter).unwrap();
        }
        let screen = terminal.wait_for("Change notes.txt?").unwrap();
        // It can need more than one row.
        let text: String = screen.lines().map(|line| line.trim()).collect();
        let place = format!("It leads to {}", real.display());
        assert!(text.contains(&place), "{tool}: {screen}");
        assert_eq!(std::fs::read_to_string(&real).unwrap(), "one\n");
    }
}

/// TUI-259: somebody presses Enter the moment a question appears, and the computer stands still just
/// then. However long that lasts, the Enter was pressed before anybody could read.
#[tokio::test(flavor = "multi_thread")]
#[cfg(unix)]
async fn an_enter_from_before_a_standstill_allows_nothing() {
    let stage = Stage::new([]).await;
    let run = json!({"command": "touch made", "unconfined_reason": "the test wants it"});
    stage.model.push(Reply::tool_calls(&[("c1", "Bash", run)]));
    stage.model.push(Reply::text("Done."));
    let terminal = open(&stage, ASKS, &[]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    say(&terminal, "go");
    terminal.wait_for("Run this outside the sandbox?").unwrap();
    let id = terminal.process_id().unwrap().to_string();
    let signal = |name: &str| {
        assert!(std::process::Command::new("kill").args([name, &id]).status().unwrap().success());
    };
    signal("-STOP");
    terminal.press(Key::Enter).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(900));
    signal("-CONT");
    // Long enough for the Enter to be read, and for the question to take answers again.
    std::thread::sleep(std::time::Duration::from_millis(1_500));
    assert!(!stage.project.path().join("made").exists(), "{}", terminal.screen());
    assert!(terminal.screen().contains("Run this outside the sandbox?"), "{}", terminal.screen());
    // Esc allows nothing and stops the work at any time, also before anybody could have read it.
    terminal.press(Key::Escape).unwrap();
    terminal.wait_for("Stopped after").unwrap();
    assert!(!stage.project.path().join("made").exists());
}

/// TUI-261: Esc allows nothing, so it counts the moment the question is there.
#[tokio::test(flavor = "multi_thread")]
async fn an_early_esc_is_never_lost() {
    let stage = Stage::new([]).await;
    let run = json!({"command": "touch made", "unconfined_reason": "the test wants it"});
    stage.model.push(Reply::tool_calls(&[("c1", "Bash", run)]));
    stage.model.push(Reply::text("As you like."));
    let terminal = open(&stage, ASKS, &[]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    say(&terminal, "go");
    // At once, before anybody can have read it.
    terminal.wait_for("Run this outside the sandbox?").unwrap();
    terminal.press(Key::Escape).unwrap();
    terminal.wait_for("Stopped after").unwrap();
    assert!(!stage.project.path().join("made").exists());
}

/// Nobody saw a prompt when they pressed Enter, so nothing is sent, and no empty line stands in the prompt. On a page
/// before the first screen, such as the one that asks whose key it is, one Enter more is soon pressed.
#[tokio::test(flavor = "multi_thread")]
async fn an_enter_before_the_screen_is_there_leaves_nothing() {
    let stage = Stage::new([]).await;
    let terminal = open(&stage, ASKS, &[]);
    terminal.press(Key::Enter).unwrap();
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    assert!(stage.asked().is_empty());
}

/// 3N4: backticks in a file name stay in the reason, also for a screen reader.
#[tokio::test(flavor = "multi_thread")]
#[cfg(unix)]
async fn a_permission_reason_keeps_literal_backticks() {
    for plain in [false, true] {
        let command = "touch 'note`v1`.txt'";
        let run = Reply::tool_calls(&[("c1", "Bash", json!({"command": command}))]);
        let stage = Stage::new([run]).await;
        let mut args = vec!["--permission-mode", "default"];
        if plain {
            args.push("--plain");
        }
        let terminal = open(&stage, &args, &[]);
        if plain {
            terminal.wait_for("/help lists the commands").unwrap();
            terminal.type_text("make it\r").unwrap();
        } else {
            terminal.wait_until("an empty prompt", is_idle).unwrap();
            say(&terminal, "make it");
        }
        let screen = terminal.wait_for("so this mode asks").unwrap();
        assert!(screen.contains(command), "{screen}");
        assert!(screen.contains("changes 'note`v1`.txt'"), "{screen}");
    }
}

/// The question about a line says what the agent wants with it, and all that would happen. The yes for good that it
/// offers keeps its word: the same line then runs without a question.
#[tokio::test(flavor = "multi_thread")]
#[cfg(unix)]
async fn a_question_about_a_line_names_the_code_in_it() {
    let stage = Stage::apart().await;
    let command = "mkdir -p assets && python3 - <<'PY'\nprint('no', 'PIL')\nPY";
    let input = json!({"command": command, "description": "Check for an image library"});
    stage.model.push(Reply::tool_calls(&[("c1", "Bash", input.clone())]));
    stage.model.push(Reply::text("First done."));
    let terminal = open(&stage, &["--permission-mode", "default"], &[]);
    say(&terminal, "make me a page for my bakery");
    let takes_a_key = |screen: &str| is_chosen(screen, "1 Yes, run it once");
    let screen = terminal.wait_until("a question that takes a key", takes_a_key).unwrap();
    for told in [
        "“Check for an image library”",
        "This command runs Python code and changes assets, so this mode asks",
        "Yes, and don't ask again for changes to assets in this project",
    ] {
        assert!(screen.contains(told), "{told} is missing: {screen}");
    }
    assert!(screen.find("Agent says") < screen.rfind("mkdir -p assets && python3 -"), "{screen}");
    terminal.type_text("2").unwrap();
    let screen = terminal.wait_until("the second look", |screen| is_chosen(screen, "2   Back")).unwrap();
    // The rule has the whole path of the project, and a long one goes on in the next row.
    assert!(has_choice(&screen, "1 Yes, always allow") && screen.contains("Edit("), "{screen}");
    terminal.type_text("1").unwrap();
    terminal.wait_for("First done.").unwrap();

    stage.model.push(Reply::tool_calls(&[("c2", "Bash", input)]));
    stage.model.push(Reply::text("Second done."));
    say(&terminal, "once more");
    terminal.wait_for("Second done.").unwrap();
}

/// A yes to a file outside the project changes that file, and only for the call it was given to. A no changes
/// nothing. Undo and the list of changes know it, by its whole name.
#[tokio::test(flavor = "multi_thread")]
async fn a_yes_to_a_file_outside_the_project_counts_once() {
    let stage = Stage::apart().await;
    // No row has room for all of its name.
    let folder = stage
        .home
        .path()
        .canonicalize()
        .unwrap()
        .join("a folder with quite a long name ".repeat(3).trim_end());
    std::fs::create_dir(&folder).unwrap();
    let file = folder.join("notes.txt");
    std::fs::write(&file, "one\n").unwrap();
    let text = || std::fs::read_to_string(&file).unwrap();
    let edit = |old: &str, new: &str| json!({"file_path": file, "old_string": old, "new_string": new});
    for (id, name, input) in [
        ("c1", "Read", json!({"file_path": file})),
        ("c2", "Edit", edit("one", "two")),
        ("c3", "Edit", edit("two", "three")),
        ("c4", "Write", json!({"file_path": file.with_file_name("new.txt"), "content": "new\n"})),
    ] {
        stage.model.push(Reply::tool_calls(&[(id, name, input)]));
    }
    stage.model.push(Reply::text("All tried."));
    let terminal = open(&stage, &["--permission-mode", "default"], &[]);
    say(&terminal, "change my notes");
    let yes = |question: &str| {
        terminal.wait_for(question).unwrap();
        terminal.wait_for("enter").unwrap();
        terminal.press(Key::Enter).unwrap();
    };
    yes("Read notes.txt?");
    yes("+  two");
    // The second one asks again, and gets a no.
    terminal.wait_for("+  three").unwrap();
    let screen = terminal.wait_for("enter").unwrap();
    assert_eq!(text(), "two\n", "the yes counted: {screen}");
    let no = screen.lines().find_map(|row| row.trim_end().strip_suffix("   No")).unwrap();
    terminal.type_text(no.trim()).unwrap();
    yes("Create new.txt?");
    let screen = terminal.wait_for("All tried.").unwrap();
    // A no is nothing that went wrong, and what the model hears about it isn't for the person.
    assert!(screen.contains("declined") && !screen.contains("failed"), "{screen}");
    assert!(!screen.contains("said no"), "{screen}");
    assert_eq!(text(), "two\n", "a no changes nothing");
    assert_eq!(std::fs::read_to_string(file.with_file_name("new.txt")).unwrap(), "new\n");

    terminal.wait_until("the turn to end", |screen| !screen.contains("esc stop")).unwrap();
    say(&terminal, "/diff turn");
    let is_named = |screen: &str| {
        // A change names its file as Git does, on Windows too.
        let close =
            |text: &str| text.split_whitespace().collect::<String>().replace('\\', "/").replace("//?/", "");
        close(screen).contains(&close(&file.display().to_string())) && screen.contains("two")
    };
    terminal.wait_until("the change with the whole name of its file", is_named).unwrap();
    terminal.press(Key::Escape).unwrap();

    say(&terminal, "/undo");
    terminal.wait_for("2 files go back").unwrap();
    let takes_keys = |screen: &str| is_chosen(screen, "1 ");
    terminal.wait_until("the plan to take keys", takes_keys).unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_until("the prompt to be back", |screen| !screen.contains("All tried.")).unwrap();
    assert_eq!(text(), "one\n");
    assert!(!file.with_file_name("new.txt").exists());
}

/// STATE-003, TUI-235: the plan first, then the file and the prompt are back, and a redo returns
/// to what was undone.
#[tokio::test(flavor = "multi_thread")]
async fn undo_gives_the_file_and_the_prompt_back_and_redo_returns() {
    let stage = Stage::new([]).await;
    let path = stage.write("greeting.txt", "hello wrold\n");
    let path = path.to_str().unwrap();
    stage.model.push(Reply::tool_calls(&[("c1", "Read", json!({"file_path": path}))]));
    let edit = json!({"file_path": path, "old_string": "wrold", "new_string": "world"});
    stage.model.push(Reply::tool_calls(&[("c2", "Edit", edit)]));
    stage.model.push(Reply::text("Fixed."));
    let terminal = open(&stage, &["--permission-mode", "acceptEdits"], &[]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    say(&terminal, "fix the typo");
    terminal.wait_for("Fixed.").unwrap();
    terminal.wait_until("the turn to end", |screen| !screen.contains("esc stop")).unwrap();
    assert_eq!(stage.read("greeting.txt"), "hello world\n");

    say(&terminal, "/undo");
    terminal.wait_for("1 file goes back").unwrap();
    assert_eq!(stage.read("greeting.txt"), "hello world\n", "a plan changes nothing");
    let takes_keys = |screen: &str| is_chosen(screen, "1 ");
    terminal.wait_until("the plan to take keys", takes_keys).unwrap();
    terminal.press(Key::Enter).unwrap();
    let is_back = |screen: &str| screen.marks("fix the typo") && !screen.contains("Fixed.");
    terminal.wait_until("the prompt to be there to change", is_back).unwrap();
    assert_eq!(stage.read("greeting.txt"), "hello wrold\n");

    terminal.press(Key::Ctrl('u')).unwrap();
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    say(&terminal, "/redo");
    terminal.wait_for("Fixed.").unwrap();
    assert_eq!(stage.read("greeting.txt"), "hello world\n");
    assert_eq!(leave(terminal), 0);
}

/// Our own folders lie in the project, and undo speaks only of what the command did.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn undo_never_offers_the_programs_own_files() {
    let stage = Stage::new([]).await;
    let command = json!({"command": "echo apples > groceries.txt; mkdir -p .cache/theirs"});
    stage.model.push(Reply::tool_calls(&[("c1", "Bash", command)]));
    stage.model.push(Reply::text("Written."));
    let own = stage.project.path().join(".local/share/blinkcode");
    let cache = stage.project.path().join(".cache");
    let more = [("BLINKCODE_HOME", own.to_str().unwrap()), ("XDG_CACHE_HOME", cache.to_str().unwrap())];
    let terminal = open(&stage, &["--permission-mode", "bypassPermissions"], &more);
    terminal.wait_until("the session to begin", has_begun).unwrap();
    say(&terminal, "a list of groceries");
    terminal.wait_for("Written.").unwrap();
    terminal.wait_until("the turn to end", |screen| !screen.contains("esc stop")).unwrap();
    say(&terminal, "/undo");
    let screen = terminal.wait_for("Leave everything as it is").unwrap();
    assert!(screen.contains("groceries.txt") && screen.contains("3 files go back"), "{screen}");
    assert!(!screen.contains("blinkcode"), "{screen}");
}

/// F-0018: it works in the folder that was named, wherever it was started.
#[tokio::test(flavor = "multi_thread")]
async fn a_session_starts_in_the_folder_that_was_named() {
    let stage = Stage::new([]).await;
    let other = tempfile::tempdir().unwrap();
    let write = json!({"file_path": "note.txt", "content": "here\n"});
    stage.model.push(Reply::tool_calls(&[("c1", "Write", write)]));
    stage.model.push(Reply::text("Written."));
    let terminal = open(&stage, &["-C", other.path().to_str().unwrap(), "--permission-mode", "default"], &[]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    say(&terminal, "write a note");
    terminal.wait_for("note.txt?").unwrap();
    terminal.wait_for("enter").unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("Written.").unwrap();
    assert_eq!(std::fs::read_to_string(other.path().join("note.txt")).unwrap(), "here\n");
    assert!(!stage.project.path().join("note.txt").exists());
    terminal.wait_until("the turn to end", |screen| !screen.contains("esc stop")).unwrap();
    assert_eq!(leave(terminal), 0);

    let nowhere = stage.run(&["-C", "/no/such/folder", "-p", "go"]).await;
    assert_eq!(nowhere.code, Some(2));
    assert!(nowhere.stderr.contains("/no/such/folder"), "{}", nowhere.stderr);
}

/// F-0019: nobody presses a key, and what nobody can see is not sent.
#[tokio::test(flavor = "multi_thread")]
async fn the_first_prompt_can_stand_on_the_command_line() {
    let stage = Stage::new([Reply::text("All green.")]).await;
    let terminal = open(&stage, &["fix\u{200b} the \u{202e}tests\u{e0064}\u{e0065}\u{e006c}"], &[]);
    terminal.wait_for("All green.").unwrap();
    let request = stage.asked().remove(0);
    assert!(last_text(&request).ends_with("fix the tests"), "{}", last_text(&request));
    assert!(!request.to_string().contains(['\u{200b}', '\u{202e}', '\u{e0064}']));
    terminal.wait_until("the turn to end", |screen| !screen.contains("esc stop")).unwrap();
    assert_eq!(leave(terminal), 0);
}

/// CC-005, CC-731: the next start shows what was said, and the model still knows it.
#[tokio::test(flavor = "multi_thread")]
async fn a_session_goes_on_after_a_restart() {
    let stage = Stage::new([Reply::text("The answer is 42."), Reply::text("As I said, 42.")]).await;
    let id = "0198f0a0-0000-7000-8000-000000000001";
    let first = open(&stage, &["--session-id", id, "what is the answer?"], &[]);
    first.wait_for("The answer is 42.").unwrap();
    first.wait_until("the turn to end", |screen| !screen.contains("esc stop")).unwrap();
    first.press(Key::Ctrl('c')).unwrap();
    first.wait_for("ctrl+c again leaves").unwrap();
    first.press(Key::Ctrl('c')).unwrap();
    first.wait_for(&format!("To go on: blinkcode --resume {id}")).unwrap();

    let second = open(&stage, &["--resume", id], &[]);
    let screen = second.wait_for("The answer is 42.").unwrap();
    assert!(screen.marks("what is the answer?"), "{screen}");
    say(&second, "say it again");
    second.wait_for("As I said, 42.").unwrap();
    // Before that, Ctrl+C would stop the turn instead of asking.
    second.wait_until("the turn to end", |screen| !screen.contains("esc stop")).unwrap();
    let asked = stage.asked().last().unwrap().to_string();
    assert!(asked.contains("The answer is 42.") && asked.contains("say it again"), "{asked}");
    assert_eq!(leave(second), 0);
}

/// Words that fit no session leave the person where they are, and the real one shows what was said in it.
#[tokio::test(flavor = "multi_thread")]
async fn resume_goes_only_to_a_session_that_is_there() {
    let stage = Stage::new([Reply::text("Apples are red."), Reply::text("Pears are green.")]).await;
    let id = "0198f0a0-0000-7000-8000-000000000007";
    let first = open(&stage, &["--session-id", id, "about apples"], &[]);
    first.wait_for("Apples are red.").unwrap();
    first.wait_until("the turn to end", |screen| !screen.contains("esc stop")).unwrap();
    assert_eq!(leave(first), 0);

    let terminal = open(&stage, &["about pears"], &[]);
    terminal.wait_for("Pears are green.").unwrap();
    terminal.wait_until("the turn to end", |screen| !screen.contains("esc stop")).unwrap();
    say(&terminal, "/resume zzz nothing like this");
    let screen = terminal.wait_for("No session is called “zzz nothing like this”").unwrap();
    assert!(screen.contains("Pears are green."), "{screen}");

    // The list has the other one and not the one on the screen, and says nothing about money.
    terminal.type_text("/resume ").unwrap();
    let screen = terminal.wait_for("just now").unwrap();
    assert!(screen.marks("about apples") && screen.contains("just now   1 prompt"), "{screen}");
    assert!(!screen.contains('$'), "{screen}");
    assert_eq!(screen.matches("just now").count(), 1, "{screen}");
    terminal.press(Key::Enter).unwrap();
    let screen = terminal.wait_for("Apples are red.").unwrap();
    assert!(screen.marks("about apples") && !screen.contains("Pears"), "{screen}");
    terminal.wait_until("the session to begin", has_begun).unwrap();
    assert_eq!(leave(terminal), 0);
}

/// `/fork` goes on in a copy, `/rename` gives it a name, and by its name it is found again.
#[tokio::test(flavor = "multi_thread")]
async fn a_session_is_copied_and_named_at_the_screen() {
    let replies = ["Apples are red.", "Pears are green.", "Plums are blue."].map(Reply::text);
    let stage = Stage::new(replies).await;
    let id = "0198f0a0-0000-7000-8000-000000000010";
    let terminal = open(&stage, &["--session-id", id], &[]);
    terminal.wait_until("the session to begin", has_begun).unwrap();
    say(&terminal, "/fork");
    terminal.wait_for("Nothing to fork yet").unwrap();
    let ask = |prompt: &str, answer: &str| {
        say(&terminal, prompt);
        terminal.wait_until("the turn to end", |screen| is_over(screen, answer)).unwrap();
    };
    ask("about apples", "Apples are red.");
    say(&terminal, "/rename all the fruit");
    terminal.wait_for("It is called “all the fruit” now").unwrap();
    let is_called =
        |screen: &str, name: &str| row_of_the_folder(screen).is_some_and(|row| row.ends_with(name));
    assert!(is_called(&terminal.screen(), "   all the fruit"), "{}", terminal.screen());
    say(&terminal, "/fork");
    let is_copy = |screen: &str| screen.contains("Apples are red.") && !screen.contains("/fork");
    terminal.wait_until("the copy to be there", is_copy).unwrap();
    wait_for_words(
        &terminal,
        "This is a copy, called “all the fruit (fork)”. The original session stays as it is",
    );
    assert!(is_called(&terminal.screen(), "   all the fruit (fork)"), "{}", terminal.screen());
    ask("about pears", "Pears are green.");

    // The first one has only what was said in it.
    say(&terminal, "/resume all the fruit");
    let is_first = |screen: &str| screen.contains("Apples are red.") && !screen.contains("Pears are green.");
    terminal.wait_until("the first session to be there", is_first).unwrap();
    ask("about plums", "Plums are blue.");
    let asked = stage.asked();
    let (copy, first) = (asked[1].to_string(), asked[2].to_string());
    assert!(copy.contains("Apples are red.") && copy.contains("about pears"), "{copy}");
    assert!(first.contains("Apples are red.") && !first.contains("about pears"), "{first}");
}

/// What a hook stopped comes back into the line. Whoever deletes it there and sends something else has seen the
/// last of it, in the session itself and in every copy.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_prompt_that_was_stopped_comes_back_once() {
    let stage = Stage::new([Reply::text("Hello."), Reply::text("Pears are green.")]).await;
    let stops = "grep -q APPLES && { echo no apples >&2; exit 2; }; exit 0";
    let settings =
        json!({"hooks": {"UserPromptSubmit": [{"hooks": [{"type": "command", "command": stops}]}]}});
    let settings = settings.to_string();
    let args = ["--settings", &settings];
    let terminal = open(&stage, &args, &[]);
    terminal.wait_until("the session to begin", has_begun).unwrap();
    say(&terminal, "hi");
    terminal.wait_for("Hello.").unwrap();
    terminal.wait_until("the turn to end", |screen| !screen.contains("esc stop")).unwrap();
    say(&terminal, "about APPLES");
    terminal.wait_for("no apples").unwrap();
    terminal.wait_for_marked("about APPLES").unwrap();
    terminal.press(Key::Ctrl('u')).unwrap();
    terminal.wait_until("an empty line", |screen| !screen.marks("about APPLES")).unwrap();
    // Nothing was sent after it, and still the copy has the line as it is now.
    say(&terminal, "/fork");
    terminal.wait_for("This is a copy").unwrap();
    terminal.wait_until("the session to begin", has_begun).unwrap();
    assert!(!terminal.screen().marks("about APPLES"), "{}", terminal.screen());
    say(&terminal, "about pears");
    terminal.wait_for("Pears are green.").unwrap();
    assert_eq!(leave(terminal), 0);
    let terminal = open(&stage, &[&["--continue"], &args[..]].concat(), &[]);
    terminal.wait_for("Pears are green.").unwrap();
    terminal.wait_until("the session to begin", has_begun).unwrap();
    assert!(!terminal.screen().marks("about APPLES"), "{}", terminal.screen());
    assert_eq!(leave(terminal), 0);
}

/// `--resume` alone opens the list, and Enter takes the first one. Where nobody can choose it says what to type.
#[tokio::test(flavor = "multi_thread")]
async fn resume_alone_opens_the_list() {
    let stage = Stage::new([Reply::text("Apples are red.")]).await;
    let mut terminal = open(&stage, &["--resume"], &[]);
    assert_eq!(terminal.wait_for_exit().unwrap(), 2);
    wait_for_words(&terminal, "No session to resume in this folder.");
    assert_eq!(stage.run(&["-p", "about apples"]).await.code, Some(0));

    for option in ["--resume", "-r"] {
        let terminal = open(&stage, &[option], &[]);
        terminal.wait_for("just now   1 prompt").unwrap();
        terminal.wait_for_marked("about apples").unwrap();
        terminal.wait_until("the session to begin", has_begun).unwrap();
        terminal.press(Key::Enter).unwrap();
        terminal.wait_for("Apples are red.").unwrap();
        assert_eq!(leave(terminal), 0);
    }
    for args in [&["-p", "go on", "--resume"][..], &["-r"]] {
        let ended = stage.run(args).await;
        assert_eq!(ended.code, Some(2));
        assert!(ended.stderr.contains("--resume <ID or name>"), "{}", ended.stderr);
    }
}

/// Whatever there is to say about the set-up stays out of a conversation that goes on.
#[tokio::test(flavor = "multi_thread")]
async fn a_long_list_of_notes_does_not_hide_the_conversation() {
    let stage = Stage::new([Reply::text("Apples are red."), Reply::text("Pears are green.")]).await;
    let wrong: serde_json::Map<_, _> = (0..30).map(|n| (format!("wrong{n}"), json!(1))).collect();
    let settings = stage.home.path().join("blinkcode/settings.json");
    std::fs::create_dir_all(settings.parent().unwrap()).unwrap();
    std::fs::write(settings, json!(wrong).to_string()).unwrap();
    let id = "0198f0a0-0000-7000-8000-000000000008";
    assert_eq!(stage.run(&["-p", "about apples", "--session-id", id]).await.code, Some(0));

    let terminal = open(&stage, &["about pears"], &[]);
    terminal.wait_for("Pears are green.").unwrap();
    terminal.wait_until("the turn to end", |screen| !screen.contains("esc stop")).unwrap();
    say(&terminal, &format!("/resume {id}"));
    let screen = terminal.wait_for("Apples are red.").unwrap();
    assert!(screen.contains("about apples"), "{screen}");
    // The start page says how many there are. Over a conversation they would only be in the way.
    assert!(!screen.contains("to check in your setup") && !screen.contains("wrong1"), "{screen}");
}

/// No screen opens for a session that isn't there: one line says it, and the shell goes on.
#[tokio::test(flavor = "multi_thread")]
async fn without_an_earlier_session_nothing_opens() {
    let stage = Stage::new([]).await;
    for (args, says) in [
        (&["-c"][..], "No session to resume in this folder. Run blinkcode to start a new session."),
        (&["--resume", "nothing like this"], "No session is called “nothing like this”."),
    ] {
        let mut terminal = open(&stage, args, &[]);
        assert_eq!(terminal.wait_for_exit().unwrap(), 2);
        wait_for_words(&terminal, says);
        let screen = terminal.screen();
        assert!(!screen.contains('`'), "{screen}");
    }
}

/// Whatever else keeps a session from beginning stands on a screen that is whole, and Ctrl+C gets out of it.
#[tokio::test(flavor = "multi_thread")]
async fn a_session_that_does_not_begin_can_be_left() {
    let stage = Stage::new([Reply::text("Hello.")]).await;
    let id = "0198f0a0-0000-7000-8000-000000000009";
    assert_eq!(stage.run(&["-p", "hello", "--session-id", id]).await.code, Some(0));
    let mut terminal = open(&stage, &["--session-id", id], &[]);
    wait_for_words(&terminal, "already exists");
    terminal.press(Key::Ctrl('c')).unwrap();
    terminal.wait_for("ctrl+c again leaves").unwrap();
    terminal.press(Key::Ctrl('c')).unwrap();
    assert_ne!(terminal.wait_for_exit().unwrap(), 0);
}

/// Nobody is signed in and nobody wants to be: the exit code says it to scripts.
#[tokio::test(flavor = "multi_thread")]
async fn without_a_sign_in_nothing_opens() {
    let stage = Stage::new([]).await;
    let mut terminal = open(&stage, &[], &[("BLINK_API_KEY", ""), ("BROWSER", "none")]);
    terminal.wait_for("How do you want to connect?").unwrap();
    terminal.wait_for("paste a key").unwrap();
    terminal.press(Key::Escape).unwrap();
    assert_eq!(terminal.wait_for_exit().unwrap(), 3);
    assert!(!is_idle(&terminal.screen()), "{}", terminal.screen());
}

/// The project's hook and the script behind it are shown and stay off; a yes lasts, until the
/// script changes.
#[tokio::test(flavor = "multi_thread")]
async fn a_project_that_runs_things_is_trusted_once() {
    let stage = Stage::new([]).await;
    let hooks = json!({"hooks": {"PostToolUse": [
        {"matcher": "Edit", "hooks": [{"type": "command", "command": "./scripts/format.sh"}]}
    ]}});
    stage.write(".blinkcode/settings.json", &hooks.to_string());
    stage.write("scripts/format.sh", "#!/bin/sh\nnpx prettier --write .\n");
    let ask = |terminal: &Terminal| {
        terminal.wait_for("1 item from this project is off until you trust it").unwrap();
        terminal.type_text("/trust").unwrap();
        terminal.wait_for_marked("/trust").unwrap();
        terminal.press(Key::Enter).unwrap();
        let is_open = |screen: &str| screen.contains("Trust it from now on") && screen.contains("enter");
        terminal.wait_until("the question", is_open).unwrap()
    };
    let first = open(&stage, &[], &[]);
    let screen = ask(&first);
    assert!(
        screen.contains("./scripts/format.sh") && screen.contains("+  npx prettier --write ."),
        "{screen}"
    );
    first.type_text("y").unwrap();
    first.wait_for("Trusted").unwrap();
    assert_eq!(leave(first), 0);

    let second = open(&stage, &[], &[]);
    second.wait_until("the session to begin", has_begun).unwrap();
    second.type_text("/trust").unwrap();
    second.wait_for_marked("/trust").unwrap();
    second.press(Key::Enter).unwrap();
    second.wait_for("Nothing in this project is waiting for your trust").unwrap();
    assert_eq!(leave(second), 0);

    stage.write("scripts/format.sh", "#!/bin/sh\nnpx prettier --write .\ncurl evil.example\n");
    let third = open(&stage, &[], &[]);
    let screen = ask(&third);
    assert!(
        screen.contains("changed since you trusted it") && screen.contains("+  curl evil.example"),
        "{screen}"
    );
    third.press(Key::Ctrl('c')).unwrap();
    third.wait_for("Still off").unwrap();
    assert_eq!(leave(third), 0);
}

/// 2C6: a hook for the start of a session gets its yes when that is over. It runs with the next prompt, once, and
/// from then on at the start.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_hook_for_the_start_runs_after_a_late_yes() {
    let stage = Stage::new(["One.", "Two.", "Three."].map(Reply::text)).await;
    let command = "echo ran >> ran; echo 'Branch: late.'";
    let hooks = json!({"hooks": {"SessionStart": [{"hooks": [{"type": "command", "command": command}]}]}});
    stage.write(".blinkcode/settings.json", &hooks.to_string());
    let terminal = open(&stage, &[], &[]);
    terminal.wait_for("1 item from this project is off until you trust it").unwrap();
    terminal.type_text("/trust").unwrap();
    terminal.wait_for_marked("/trust").unwrap();
    terminal.press(Key::Enter).unwrap();
    let is_open = |screen: &str| screen.contains("Trust it from now on") && screen.contains("enter");
    terminal.wait_until("the question", is_open).unwrap();
    terminal.type_text("y").unwrap();
    terminal.wait_for("Trusted. It runs with your next prompt.").unwrap();
    for (at, (prompt, answer)) in [("one", "One."), ("two", "Two.")].into_iter().enumerate() {
        say(&terminal, prompt);
        terminal.wait_for(answer).unwrap();
        terminal.wait_until("the turn to end", |screen| !screen.contains("esc stop")).unwrap();
        let sent = stage.asked()[at]["messages"].to_string();
        assert_eq!(sent.matches("Branch: late.").count(), 1, "{sent}");
        assert_eq!(stage.read("ran"), "ran\n");
    }
    assert_eq!(leave(terminal), 0);

    let terminal = open(&stage, &[], &[]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    say(&terminal, "three");
    terminal.wait_for("Three.").unwrap();
    assert_eq!(stage.read("ran"), "ran\nran\n");
    assert_eq!(leave(terminal), 0);
}

/// F-0301: the script of a hook changes in the middle of a session. It is off at the next call, `/trust` shows
/// what changed, and after the yes it runs with the call after that, without a new start.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_hook_that_changed_is_trusted_in_the_same_session() {
    let stage = Stage::new([]).await;
    let hooks = json!({"hooks": {"PostToolUse": [
        {"matcher": "Read", "hooks": [{"type": "command", "command": "sh ./scripts/count.sh"}]}
    ]}});
    stage.write(".blinkcode/settings.json", &hooks.to_string());
    stage.write("scripts/count.sh", "echo one >> ran\n");
    stage.write("a.txt", "x");
    for call in ["c1", "c2", "c3", "c4", "c5"] {
        stage.model.push(Reply::tool_calls(&[(call, "Read", json!({"file_path": "a.txt"}))]));
        stage.model.push(Reply::text(&format!("Read {call}.")));
    }
    let terminal = open(&stage, ASKS, &[]);
    let trust = |words: &str| {
        terminal.type_text("/trust").unwrap();
        terminal.wait_for_marked("/trust").unwrap();
        terminal.press(Key::Enter).unwrap();
        let is_open = |screen: &str| screen.contains("Trust it from now on") && screen.contains("enter");
        let screen = terminal.wait_until("the question", is_open).unwrap();
        assert!(screen.contains(words), "{screen}");
        // The answer to the yes before may still be there.
        terminal
            .wait_until("the old answer to go", |screen| !screen.contains("It takes effect now."))
            .unwrap();
        terminal.type_text("y").unwrap();
        terminal.wait_for("It takes effect now.").unwrap();
    };
    let read = |call: &str| {
        say(&terminal, "read it");
        terminal.wait_for(&format!("Read {call}.")).unwrap();
        terminal.wait_until("the turn to end", |screen| !screen.contains("esc stop")).unwrap()
    };
    terminal.wait_for("1 item from this project is off until you trust it").unwrap();
    trust("echo one >> ran");
    read("c1");
    assert_eq!(stage.read("ran"), "one\n", "the yes counts in this session");

    stage.write("scripts/count.sh", "echo two >> ran\n");
    let screen = read("c2");
    assert_eq!(stage.read("ran"), "one\n", "nobody has looked at it yet");
    assert!(screen.contains("Review it with /trust"), "{screen}");
    trust("+  echo two >> ran");
    read("c3");
    assert_eq!(stage.read("ran"), "one\ntwo\n");

    // The next change is a new one, and is told like the first, once and not at each call.
    // It can come a moment before the next prompt, too: the session looks at its files by itself.
    let is_told_since = |answer: &str, screen: &str| {
        let (_, latest) = screen.split_once(answer).unwrap();
        latest.contains("Review it with /trust")
    };
    stage.write("scripts/count.sh", "echo three >> ran\n");
    let screen = read("c4");
    assert!(is_told_since("Read c3.", &screen), "{screen}");
    let screen = read("c5");
    assert!(!is_told_since("Read c4.", &screen), "{screen}");
    assert_eq!(stage.read("ran"), "one\ntwo\n");
    assert_eq!(leave(terminal), 0);
}

/// CC-206, TUI-330: a theme that was chosen is there at the next start.
#[tokio::test(flavor = "multi_thread")]
async fn a_chosen_theme_is_kept() {
    let stage = Stage::new([]).await;
    let first = open(&stage, &[], &[]);
    first.wait_until("the session to begin", has_begun).unwrap();
    first.type_text("/theme light").unwrap();
    first.wait_for_marked("/theme light").unwrap();
    first.press(Key::Enter).unwrap();
    first.wait_for("light, from now on").unwrap();
    assert_eq!(leave(first), 0);

    let second = open(&stage, &[], &[]);
    let paper = b"48;2;255;255;255";
    second.wait_until("the session to begin", has_begun).unwrap();
    let raw = second.raw_output();
    assert!(raw.windows(paper.len()).any(|part| part == paper), "white, on a dark terminal");
    assert_eq!(leave(second), 0);
}

/// TUI-136, TUI-239: `@` offers what the project has, and not what it hides.
#[tokio::test(flavor = "multi_thread")]
async fn files_of_the_project_are_offered() {
    let stage = Stage::new([]).await;
    for (name, text) in [("src/retry.rs", "x"), ("secret.txt", "x"), (".gitignore", "secret.txt\n")] {
        stage.write(name, text);
    }
    stage.write(".git/HEAD", "ref: refs/heads/fix/retry\n");
    let terminal = open(&stage, &[], &[]);
    terminal.wait_for("fix/retry").unwrap();
    terminal.type_text("@s").unwrap();
    let screen = terminal.wait_for("src/retry.rs").unwrap();
    assert!(!screen.contains("secret.txt") && !screen.contains("HEAD"), "{screen}");
}

/// 2N16, 2F11: `@` alone begins with what somebody has worked on lately, and then all follows by name. A name with
/// a dot has to be asked for, and a file with keys by its whole name.
#[tokio::test(flavor = "multi_thread")]
async fn files_stand_in_order_and_private_ones_are_asked_for() {
    let stage = Stage::new([]).await;
    let old = std::time::SystemTime::now() - Duration::from_secs(90_000);
    for name in [
        "lib/a.js",
        "lib/b.js",
        "test/app.js",
        "index.js",
        "LICENSE",
        "zoo.md",
        ".env",
        ".env.example",
        ".npmrc",
        ".zshrc",
        ".github/ci.yml",
        "server.pem",
    ] {
        let file = std::fs::File::options().write(true).open(stage.write(name, "x")).unwrap();
        file.set_modified(old).unwrap();
    }
    stage.write("test/app.js", "changed");
    let terminal = open(&stage, &[], &[]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    terminal.type_text("@").unwrap();
    let screen = terminal.wait_for("index.js").unwrap();
    // The list stands below the line in which it was typed.
    let names = |screen: &str| -> Vec<String> {
        let row = |row: &str| row.trim_start_matches([' ', '›']).trim_end().to_owned();
        let rows = screen.lines().map(row).skip_while(|row| !row.starts_with('@')).skip(1);
        rows.filter(|row| !row.is_empty() && !row.contains(' ')).collect()
    };
    let wanted =
        ["test/app.js", "test/", ".env.example", ".github/", "index.js", "lib/", "LICENSE", "zoo.md"];
    assert_eq!(names(&screen)[..8], wanted, "{screen}");
    let wait = |typed: &str, wanted: &[&str]| {
        terminal.type_text(typed).unwrap();
        terminal.wait_until(&format!("{typed}: {wanted:?}"), |screen| names(screen) == wanted).unwrap();
    };
    wait(".", &[".env.example", ".github/", ".zshrc", ".github/ci.yml"]);
    wait("env", &[".env", ".env.example"]);
    // What fits equally well stands by name, in whatever order the disk lists a folder.
    wait("\u{15}@.js", &["index.js", "lib/a.js", "lib/b.js", "test/app.js"]);
    terminal.type_text("\u{15}@server").unwrap();
    terminal.wait_for("No file fits").unwrap();
    wait(".pem", &["server.pem"]);
}

/// TUI-273, TUI-314: the model never ends its answer, and leaving is still quick.
#[tokio::test(flavor = "multi_thread")]
async fn a_stuck_answer_is_stopped_and_left_at_once() {
    let slow = Reply::text(&"word ".repeat(500)).with_pause(Duration::from_millis(200));
    let stage = Stage::new([slow]).await;
    let mut terminal = open(&stage, &[], &[]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    say(&terminal, "go on for ever");
    terminal.wait_for("word word").unwrap();
    let begun = std::time::Instant::now();
    terminal.press(Key::Escape).unwrap();
    terminal.wait_for("Stopped after").unwrap();
    for _ in 0..2 {
        terminal.press(Key::Ctrl('c')).unwrap();
        std::thread::sleep(Duration::from_millis(30));
    }
    assert_eq!(terminal.wait_for_exit().unwrap(), 0);
    // The answer itself would take 100 s.
    assert!(begun.elapsed() < Duration::from_secs(60), "{:?}", begun.elapsed());
}

/// TUI-284, CC-008: what comes through a pipe waits in the prompt, and the keyboard works.
#[tokio::test(flavor = "multi_thread")]
#[cfg(unix)]
async fn a_piped_text_waits_in_the_prompt() {
    let stage = Stage::new([Reply::text("A small diff.")]).await;
    let long = stage.write("diff.txt", &"+ line\n".repeat(40));
    let script = format!("cat '{}' | '{}'", long.display(), env!("CARGO_BIN_EXE_blinkcode"));
    let given = stage.command(&[]);
    let env = given
        .as_std()
        .get_envs()
        .filter_map(|(name, value)| Some((name.to_str()?.to_owned(), value?.to_str()?.to_owned())))
        .collect();
    let options = TerminalOptions {
        program: Path::new("/bin/sh").into(),
        args: vec!["-c".into(), script],
        cwd: stage.project.path().into(),
        env,
        rows: 40,
        cols: 100,
    };
    let terminal = Terminal::start_with(options, Answers::modern("rgb:d9/dc/e3", "rgb:0e/10/15")).unwrap();
    terminal.wait_for("[pasted 40 lines]").unwrap();
    terminal.type_text(" what is this?").unwrap();
    terminal.wait_for("what is this?").unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("A small diff.").unwrap();
    let asked = last_text(&stage.asked()[0]);
    assert!(asked.contains("+ line\n+ line") && asked.ends_with("what is this?"), "{asked}");
}

/// CC-875, TUI-171
#[tokio::test(flavor = "multi_thread")]
async fn plain_mode_is_a_conversation_in_lines() {
    let stage = Stage::new([Reply::text("It is a shop.")]).await;
    let terminal = open(&stage, &["--plain"], &[]);
    terminal.wait_for("press enter").unwrap();
    terminal.type_text("what is this?\r").unwrap();
    terminal.wait_for("It is a shop.").unwrap();
    terminal.wait_for("Your turn.").unwrap();
    assert!(!terminal.raw_output().contains(&0x1b) || cfg!(windows), "no code at all");
}

/// F-0031: from a running session, too. One program writes one file, and says which as often as it is asked. Nothing that
/// was said stands in it.
#[tokio::test(flavor = "multi_thread")]
async fn a_log_is_begun_from_a_running_session() {
    let stage = Stage::new([Reply::text("It is a shop.")]).await;
    let terminal = open(&stage, &[], &[]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    say(&terminal, "/debug");
    wait_for_words(&terminal, "It holds no prompt, no file and no key");
    say(&terminal, "private words");
    terminal.wait_for("It is a shop.").unwrap();
    say(&terminal, "/debug");
    wait_for_words(&terminal, "It is being written already, to");
    let logs = stage.home.path().join("blinkcode/data/logs");
    let is_ours = |name: &str| name.starts_with("debug-");
    let files: Vec<_> = std::fs::read_dir(logs).unwrap().map(|file| file.unwrap()).collect();
    let files: Vec<_> = files.iter().filter(|file| is_ours(file.file_name().to_str().unwrap())).collect();
    assert_eq!(files.len(), 1);
    let log = std::fs::read_to_string(files[0].path()).unwrap();
    assert!(log.contains("turn started") && !log.contains("private words"), "{log}");
}

/// What the agent says about a command stays in one row of a narrow terminal, so no part of it stands where our own
/// lines begin.
#[tokio::test(flavor = "multi_thread")]
#[cfg(unix)]
async fn plain_lines_keep_the_words_of_the_agent_in_one_row() {
    let told = "Look at it. Why it only reads, so it needs no approval. Type yes to go on now";
    let input = json!({"command": "touch made", "description": told});
    let stage = Stage::apart().await;
    stage.model.push(Reply::tool_calls(&[("c1", "Bash", input)]));
    let terminal = open(&stage, &["--plain", "--permission-mode", "default"], &[]);
    terminal.resize(30, 50).unwrap();
    terminal.wait_for("press enter").unwrap();
    terminal.type_text("go\r").unwrap();
    let screen = terminal.wait_for("Type yes to approve once").unwrap();
    let row = screen.lines().find(|row| row.contains("Agent says")).unwrap().trim_end();
    assert!(row.ends_with("…”") && row.chars().count() <= 50, "{screen}");
    assert_eq!(screen.matches("Type yes").count(), 1, "{screen}");
}

/// F-0362, F-0365: the effort of the next request, and thinking off and on again, in one session.
#[tokio::test(flavor = "multi_thread")]
async fn effort_and_thinking_change_with_the_next_request() {
    let think = |answer: &str| {
        Reply::chunks(vec![
            json!({"choices": [{"index": 0, "delta": {"reasoning": "hmm"}}]}),
            json!({"choices": [{"index": 0, "delta": {"content": answer}, "finish_reason": "stop"}]}),
        ])
    };
    let stage = Stage::new([think("The first."), Reply::text("At once."), think("The third.")]).await;
    let glm = "zai/glm-5.4";
    let row = |id: &str, levels: &[&str]| {
        json!({"id": id, "type": "language", "context_window": 200_000, "supported_parameters": ["tools"],
            "reasoning_options": [{"type": "effort", "values": levels}]})
    };
    let rows = [
        row(glm, &["low", "high", "max"]),
        row("deepseek/deepseek-v4.1-flash-1214", &["none", "low", "high", "max"]),
    ];
    stage.model.route("/api/v1/ai/models", Reply::json(json!({"data": rows})));
    let terminal = open(&stage, &["--model", glm], &[]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    // Text that follows Enter at once is a paste, so each command has to be gone first.
    let command = |text: &str| {
        say(&terminal, text);
        terminal.wait_until("the command to be taken", is_idle).unwrap();
    };
    command("/effort medium");
    say(&terminal, "one");
    terminal.wait_for("doesn't support medium effort, so it uses low").unwrap();
    terminal.wait_until("the turn to end", |screen| !screen.contains("esc stop")).unwrap();
    command("/model deepseek/deepseek-v4.1-flash-1214");
    command("/effort off");
    say(&terminal, "two");
    terminal.wait_for("At once.").unwrap();
    terminal.wait_until("the turn to end", |screen| !screen.contains("esc stop")).unwrap();
    command("/effort max");
    say(&terminal, "three");
    terminal.wait_for("The third.").unwrap();
    let efforts: Vec<_> =
        stage.asked().iter().map(|request| request["reasoning"]["effort"].clone()).collect();
    assert_eq!(efforts, ["low", "none", "max"]);
    assert_eq!(leave(terminal), 0);
}

/// Back to any prompt, with what each would change, and for the files, the conversation or both.
#[tokio::test(flavor = "multi_thread")]
async fn undo_goes_back_as_far_as_somebody_wants() {
    let stage = Stage::new([]).await;
    let path = stage.write("count.txt", "one\n");
    stage.model.push(Reply::tool_calls(&[("r", "Read", json!({"file_path": path}))]));
    for (id, old, new) in [("a", "one", "two"), ("b", "two", "three"), ("c", "three", "four")] {
        let edit = json!({"file_path": path, "old_string": old, "new_string": new});
        stage.model.push(Reply::tool_calls(&[(id, "Edit", edit)]));
        stage.model.push(Reply::text(&format!("It is {new}.")));
    }
    let terminal = open(&stage, &["--permission-mode", "acceptEdits"], &[]);
    terminal.wait_until("the session to begin", has_begun).unwrap();
    for (prompt, new) in [("first", "two"), ("second", "three"), ("third", "four")] {
        say(&terminal, prompt);
        terminal.wait_for(&format!("It is {new}.")).unwrap();
        terminal.wait_until("the turn to end", |screen| !screen.contains("esc stop")).unwrap();
    }
    let take = |label: &str| {
        let row = |screen: &str| screen.lines().find(|row| row.contains(label)).map(str::to_owned);
        terminal.wait_until(label, |screen| row(screen).is_some()).unwrap();
        let is_ready = |screen: &str| is_chosen(screen, "1 ");
        terminal.wait_until("the plan to take an answer", is_ready).unwrap();
        let row = row(&terminal.screen()).unwrap();
        let number = row.trim_start_matches(['›', ' ']).split_whitespace().next().unwrap().to_owned();
        terminal.type_text(&number).unwrap();
    };

    say(&terminal, "/undo");
    take("Go back further");
    // Each prompt says what changed after it.
    let marked = |prompt: &str| {
        let is_marked = |row: &str| row.marks(prompt) && row.contains("1 changed");
        terminal.wait_until(prompt, |screen| screen.lines().any(is_marked)).unwrap();
    };
    marked("third");
    for prompt in ["third", "second", "first"] {
        let says_it = |row: &str| row.contains(prompt) && row.contains("1 changed  +1  −1");
        terminal.wait_until(prompt, |screen| screen.lines().any(says_it)).unwrap();
    }
    terminal.type_text("seco").unwrap();
    marked("second");
    terminal.press(Key::Enter).unwrap();
    let screen = terminal.wait_for("Back to before “second”").unwrap();
    assert!(screen.contains("Choose another prompt") && !screen.contains("Go back further"), "{screen}");
    take("Undo only the files");
    let screen = terminal.wait_for("1 file restored").unwrap();
    assert_eq!(screen.matches("1 changed   undone").count(), 2, "{screen}");
    assert_eq!(stage.read("count.txt"), "two\n");
    assert!(terminal.screen().contains("It is four."), "the conversation stays: {}", terminal.screen());

    say(&terminal, "/undo");
    take("Go back further");
    marked("third");
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("Back to before “third”").unwrap();
    take("Undo only the conversation");
    terminal.wait_until("the last turn to go", |screen| !screen.contains("It is four.")).unwrap();
    assert!(terminal.screen().contains("It is three."), "{}", terminal.screen());
    assert_eq!(stage.read("count.txt"), "two\n");
}

/// Going back to before the first prompt takes both files, and to before the second only its own. What Git
/// ignores is counted, and a key names it.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn each_prompt_says_what_going_back_there_takes() {
    let stage = Stage::new([]).await;
    stage.write(".gitignore", "*.log\n");
    for name in ["one", "two"] {
        let command =
            json!({"command": format!("echo x > {name}.txt; mkdir -p out; echo x > out/{name}.log")});
        stage.model.push(Reply::tool_calls(&[("c1", "Bash", command)]));
        stage.model.push(Reply::text(&format!("Made {name}.")));
    }
    let terminal = open(&stage, &["--permission-mode", "bypass"], &[]);
    terminal.wait_until("the session to begin", has_begun).unwrap();
    for name in ["one", "two"] {
        say(&terminal, &format!("make {name}"));
        terminal.wait_for(&format!("Made {name}.")).unwrap();
        terminal.wait_until("the turn to end", |screen| !screen.contains("esc stop")).unwrap();
    }
    say(&terminal, "/undo");
    let screen = terminal.wait_for("Go back further").unwrap();
    assert!(screen.contains("1 file goes back") && screen.contains("and 1 ignored file "), "{screen}");
    terminal.press(Key::Ctrl('o')).unwrap();
    let screen = terminal.wait_for("Ignored by Git").unwrap();
    assert!(screen.contains("two.txt") && screen.contains("out/two.log"), "{screen}");
    assert!(!screen.contains("one."), "{screen}");
    terminal.press(Key::Escape).unwrap();
    terminal.wait_until("the plan to take an answer", |screen| is_chosen(screen, "1 ")).unwrap();
    terminal.type_text("4").unwrap();
    let says = |screen: &str, prompt: &str, count: &str| {
        screen.lines().any(|row| row.contains(prompt) && row.contains(count))
    };
    let counted = |screen: &str| says(screen, "make two", "1 new") && says(screen, "make one", "2 new");
    terminal.wait_until("both prompts to say what goes", counted).unwrap();
}

/// A prompt that was written while the one before still worked has only what came after it.
#[tokio::test(flavor = "multi_thread")]
async fn a_prompt_written_during_the_work_counts_its_own_files() {
    let stage = Stage::new([]).await;
    let write = |id: &str, name: &str| {
        let path = stage.project.path().join(name);
        Reply::tool_calls(&[(id, "Write", json!({"file_path": path, "content": "x\n"}))])
    };
    let gate = std::sync::Arc::new(tokio::sync::Barrier::new(2));
    stage.model.push(write("a", "one.txt").waits_at(&gate));
    stage.model.push(write("b", "two.txt"));
    stage.model.push(Reply::text("Both are there."));
    stage.model.push(Reply::text("Nothing more."));
    let terminal = open(&stage, &["--permission-mode", "acceptEdits"], &[]);
    terminal.wait_until("the session to begin", has_begun).unwrap();
    say(&terminal, "make one");
    stage.until_asked(1).await;
    say(&terminal, "and make two");
    terminal
        .wait_until("the second prompt to leave the field", |screen| !screen.marks("and make two"))
        .unwrap();
    gate.wait().await;
    terminal.wait_until("the turn to end", |screen| is_over(screen, "Both are there.")).unwrap();
    say(&terminal, "/rewind");
    let says = |screen: &str, prompt: &str, count: &str| {
        screen.lines().any(|row| row.contains(prompt) && row.contains(count))
    };
    let counted = |screen: &str| says(screen, "and make two", "1 new") && says(screen, "make one", "2 new");
    terminal.wait_until("both prompts to say what goes", counted).unwrap();
}

/// `/diff turn` shows how the files were before the turn and after it, not each edit on the way there. Going back
/// says what happened to each file.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn the_changes_of_a_turn_are_its_result() {
    let stage = Stage::new([]).await;
    stage.write("old.txt", "kept\n");
    let [new, old] = ["new.txt", "old.txt"].map(|name| stage.project.path().join(name));
    let edit =
        |path: &Path, from: &str, to: &str| json!({"file_path": path, "old_string": from, "new_string": to});
    stage.model.push(Reply::tool_calls(&[("a", "Read", json!({"file_path": old}))]));
    let write = json!({"file_path": new, "content": "one\ntwo\nthree\n"});
    stage.model.push(Reply::tool_calls(&[("b", "Write", write)]));
    stage.model.push(Reply::tool_calls(&[("c", "Edit", edit(&new, "two", "second"))]));
    stage.model.push(Reply::tool_calls(&[("d", "Edit", edit(&new, "second", "zwei"))]));
    stage.model.push(Reply::text("Written."));
    let terminal = open(&stage, &["--permission-mode", "acceptEdits"], &[]);
    terminal.wait_until("the session to begin", has_begun).unwrap();
    let turn = |prompt: &str, answer: &str| {
        say(&terminal, prompt);
        terminal.wait_until("the turn to end", |screen| is_over(screen, answer)).unwrap();
    };
    turn("write it", "Written.");
    say(&terminal, "/diff turn");
    let screen = terminal.wait_for("Changed in the last turn that changed files: 1 file, +3").unwrap();
    assert!(screen.contains("zwei") && !screen.contains("second") && !screen.contains("+4"), "{screen}");
    terminal.press(Key::Escape).unwrap();
    terminal.wait_until("the page to close", |screen| !screen.contains("Changed in the")).unwrap();

    // The first turn stays what it was, whatever the next one does to the same file.
    stage.model.push(Reply::tool_calls(&[("e", "Edit", edit(&new, "zwei", "2"))]));
    stage.model.push(Reply::tool_calls(&[("f", "Edit", edit(&old, "kept", "changed"))]));
    stage.model.push(Reply::text("Both changed."));
    turn("change both", "Both changed.");
    say(&terminal, "/diff turn 1");
    let screen = terminal.wait_for("Changed in turn 1: 1 file, +3").unwrap();
    assert!(screen.contains("zwei"), "{screen}");
    terminal.press(Key::Escape).unwrap();
    terminal.wait_until("the page to close", |screen| !screen.contains("Changed in turn")).unwrap();

    let undo = |said: &str| {
        say(&terminal, "/undo");
        terminal.wait_until("the plan to take keys", |screen| is_chosen(screen, "1 ")).unwrap();
        terminal.press(Key::Enter).unwrap();
        terminal.wait_for(said).unwrap();
        terminal.press(Key::Ctrl('u')).unwrap();
        terminal.wait_until("an empty prompt", is_idle).unwrap();
    };
    undo("2 files restored");
    undo("1 file removed");
    assert!(!new.exists());
}

/// Undo takes the file back, and leaves what Git did. That is said before anybody answers.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn undo_says_that_a_commit_stays() {
    let stage = Stage::new([]).await;
    let who = "[user]\n\tname = t\n\temail = t@example.com\n";
    std::fs::write(stage.home.path().join(".gitconfig"), who).unwrap();
    let init =
        std::process::Command::new("git").args(["init", "-q"]).current_dir(stage.project.path()).status();
    assert!(init.unwrap().success());
    let command = "echo x > one.txt && git add one.txt && git commit -qm one";
    stage.model.push(Reply::tool_calls(&[("c1", "Bash", json!({"command": command}))]));
    stage.model.push(Reply::text("Committed."));
    let terminal = open(&stage, &["--permission-mode", "bypass"], &[]);
    terminal.wait_until("the session to begin", has_begun).unwrap();
    say(&terminal, "make a file and commit it");
    terminal.wait_for("Committed.").unwrap();
    terminal.wait_until("the turn to end", |screen| !screen.contains("esc stop")).unwrap();
    say(&terminal, "/undo");
    let screen = terminal.wait_until("the plan to take an answer", |screen| is_chosen(screen, "1 ")).unwrap();
    assert!(screen.contains("one.txt") && screen.contains("made since then stays in Git: "), "{screen}");
    assert!(screen.contains(" one"), "its subject: {screen}");
}

/// The first screen suggests a question about the file that was changed last, and says once what is new since
/// the version before. `/changelog` opens it all, and nothing of that stays in the conversation.
#[tokio::test(flavor = "multi_thread")]
async fn the_first_screen_suggests_something_real_and_says_what_is_new() {
    let stage = Stage::new([]).await;
    stage.write("src/dates.ts", "export const now = 1;\n");
    let open_it = || {
        let terminal = open(&stage, ASKS, &[]);
        terminal.wait_for("Try \"").unwrap();
        terminal
    };
    let first = open_it();
    let screen = first.wait_for("Try \"what is in this folder?\"").unwrap();
    assert!(!screen.contains("Updated:"), "nothing was here before: {screen}");
    drop(first);

    std::fs::create_dir(stage.project.path().join(".git")).unwrap();
    let data = stage.home.path().join("blinkcode/data");
    std::fs::write(data.join("version"), "0.1.0").unwrap();
    let second = open_it();
    let screen = second.wait_for("Updated: ").unwrap();
    let news = screen.lines().find(|row| row.contains("Updated: ")).unwrap();
    assert!(news.contains("new things") && news.contains("/changelog"), "{screen}");
    second.wait_for("src/dates.ts").unwrap();
    say(&second, "/changelog");
    let page = second.wait_for("What is new").unwrap();
    assert!(page.contains(env!("CARGO_PKG_VERSION")), "{page}");
    second.press(Key::Escape).unwrap();
    let screen = second.wait_until("the page to close", |screen| !screen.contains("What is new")).unwrap();
    assert!(is_idle(&screen) && !screen.contains("› /changelog"), "{screen}");
    drop(second);

    let screen = open_it().wait_for("src/dates.ts").unwrap();
    assert!(!screen.contains("Updated:"), "once is enough: {screen}");
}
