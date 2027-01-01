//! Small things that somebody does every day, in the real program.

#![allow(clippy::unwrap_used, reason = "a test that can't start its program should fail")]

mod support;

use std::{sync::Arc, time::Duration};

use blinkcode_testkit::look::Marks as _;
use blinkcode_testkit::{
    Key, Reply, Terminal,
    look::{has_begun, is_idle, is_over},
};
use serde_json::{Value, json};
use support::{person::*, *};
use tokio::sync::Barrier;

/// F-0613: a sentence over three rows is one line in the clipboard, and code keeps its margin and has
/// no signs of ours.
#[tokio::test(flavor = "multi_thread")]
#[cfg(unix)]
async fn marked_text_is_copied_as_it_was_written() {
    let long = format!("Begin {}end.", "with a sentence that needs more than one row ".repeat(5));
    let code = "fn main() {\n    println!(\"hi\");\n}";
    let stage = Stage::new([Reply::text(&format!("{long}\n\n```rust\n{code}\n```\n\nDone."))]).await;
    let ssh = [("SSH_CONNECTION", "1 2 3 4"), ("SSH_TTY", "/dev/pts/1")];
    let terminal = open(&stage, ASKS, &ssh);
    terminal.wait_for("Ask first").unwrap();
    say(&terminal, "go");
    terminal.wait_for("Done.").unwrap();
    terminal.wait_until("the turn to end", |screen| !screen.contains("esc stop")).unwrap();
    assert!(!terminal.screen().lines().any(|row| row.contains("Begin") && row.contains("end.")));
    mark(&terminal, "Begin", "end.");
    assert_eq!(copied(&terminal), long);
    mark(&terminal, "fn main", "Done.");
    terminal.wait_until("the code in the clipboard", |_| copied(&terminal) != long).unwrap();
    assert_eq!(copied(&terminal), format!("{code}\n\nDone."));
}

/// F-0617: it is there while the model thinks and goes when the answer comes. The view with all details has it.
#[tokio::test(flavor = "multi_thread")]
async fn thoughts_go_until_somebody_wants_them() {
    let piece = |delta: Value| json!({"choices": [{"index": 0, "delta": delta}]});
    let thought = format!("The bridge is older than the road.\n\n{}", "Two ways lead there. ".repeat(8));
    let reply = Reply::chunks(vec![
        piece(json!({"reasoning_content": thought})),
        piece(json!({"content": "Take the bridge."})),
        json!({"choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}]}),
    ]);
    let stage = Stage::new([reply]).await;
    let terminal = open(&stage, ASKS, &[]);
    terminal.wait_for("Ask first").unwrap();
    say(&terminal, "which way?");
    let screen = terminal.wait_for("Take the bridge.").unwrap();
    assert!(!screen.contains("Thought") && !screen.contains("older than"), "{screen}");
    terminal.wait_until("the turn to end", |screen| !screen.contains("esc stop")).unwrap();
    say(&terminal, "/view verbose");
    terminal.wait_for("The bridge is older than the road.").unwrap();
    say(&terminal, "/view normal");
    terminal.wait_until("it to go", |screen| !screen.contains("older than")).unwrap();
}

/// F-0659: a whole piece of work with a question, for a screen reader. Every state has its words, and
/// what was written once is never touched again. On Windows the console adds codes of its own.
#[tokio::test(flavor = "multi_thread")]
#[cfg(unix)]
async fn the_plain_screen_only_adds_lines_of_words() {
    let run = Reply::tool_calls(&[("c1", "Bash", json!({"command": "echo made > made"}))]);
    let stage = Stage::new([run, Reply::text("It is made.")]).await;
    let terminal = open(&stage, &["--plain", "--permission-mode", "default"], &[]);
    terminal.wait_for("/help lists the commands").unwrap();
    terminal.type_text("make it\r").unwrap();
    terminal.wait_for("Type yes to approve once").unwrap();
    // Nobody can have read it before that.
    std::thread::sleep(std::time::Duration::from_millis(600));
    terminal.type_text("yes\r").unwrap();
    terminal.wait_for("It is made.").unwrap();
    terminal.type_text("/exit\r").unwrap();
    let mut terminal = terminal;
    assert_eq!(terminal.wait_for_exit().unwrap(), 0);
    assert!(stage.project.path().join("made").exists());
    let raw = String::from_utf8(terminal.raw_output()).unwrap();
    assert!(!raw.contains('\x1b') && !raw.contains('\x08'), "{raw:?}");
    assert!(!raw.replace("\r\n", "\n").contains('\r'), "nothing goes back to the start of a line: {raw:?}");
    let signs: Vec<char> = raw.chars().filter(|sign| "─━│┃╭╮╰╯▍▌█●○◐✓✗▸›·".contains(*sign)).collect();
    assert!(signs.is_empty(), "{signs:?} in {raw}");
}

/// Alt with a letter, as a terminal says it that can tell it from Esc.
fn alt(terminal: &Terminal, letter: char) {
    terminal.send(format!("\x1b[{};3u", letter as u32).as_bytes()).unwrap();
}

/// F-0634: from wherever one is, and one press alone stops nobody. The session goes on.
#[tokio::test(flavor = "multi_thread")]
async fn all_agents_are_stopped_with_one_key_pressed_twice() {
    let stage = Stage::new([]).await;
    let parts = ["the parser", "the printer", "the reader"];
    let calls: Vec<_> = parts
        .iter()
        .map(|part| {
            let task =
                json!({"description": part, "prompt": format!("Work on {part}."), "run_in_background": true});
            (*part, "Task", task)
        })
        .collect();
    stage.model.push(Reply::tool_calls(&calls));
    for part in parts {
        let long = Reply::text(&"word ".repeat(2_000)).with_pause(std::time::Duration::from_millis(50));
        stage.model.answer_to(&format!("Work on {part}."), long);
    }
    stage.model.push(Reply::text("All are at work."));
    let terminal = open(&stage, ASKS, &[]);
    terminal.wait_for("Ask first").unwrap();
    say(&terminal, "go");
    terminal.wait_for("All are at work.").unwrap();
    terminal.wait_for("3 agents").unwrap();
    terminal.type_text("my draft").unwrap();
    terminal.wait_for_marked("my draft").unwrap();
    alt(&terminal, 'x');
    let screen = terminal.wait_for("alt+x again stops 3 agents").unwrap();
    assert!(screen.marks("my draft"), "{screen}");
    // The model hears that they were stopped, at once or one after the other, and has something to say about it.
    parts.iter().for_each(|_| stage.model.push(Reply::text("They stopped.")));
    stage.model.answer_to("my draft", Reply::text("I am still here."));
    alt(&terminal, 'x');
    let foot = |screen: &str| screen.lines().rev().find(|row| row.contains("Ask first")).map(str::to_owned);
    terminal
        .wait_until("nobody to be at work", |screen| foot(screen).is_some_and(|row| !row.contains("agent")))
        .unwrap();
    terminal.wait_until("the turn to end", |screen| !screen.contains("esc stop")).unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("I am still here.").unwrap();
}

/// F-0634, F-0235: an agent whose model says nothing at all, not even that it heard the request.
/// The keys end it at once, one alone and all of them, and it goes when the person goes on.
#[tokio::test(flavor = "multi_thread")]
async fn an_agent_without_an_answer_ends_with_the_keys_and_when_it_is_not_needed() {
    // Nobody comes to its gate.
    let silent = || Reply::text("Never said.").waits_at(&Arc::new(Barrier::new(2)));
    let job = || Reply::tool_calls(&[("t", "Task", json!({"description": "the parser", "prompt": "Look."}))]);
    let write = json!({"file_path": "price.txt", "content": "12\n"});
    let stage = Stage::new([job(), silent(), Reply::text("One was stopped.")]).await;
    let review = r#"{"review": {"when": "always"}}"#;
    let terminal = open(&stage, &["--permission-mode", "acceptEdits", "--settings", review], &[]);
    terminal.wait_for("Accept edits").unwrap();
    let is_alone = |screen: &str| !screen.contains("1 agent") && !screen.contains("esc stop");
    say(&terminal, "go");
    terminal.wait_for("1 agent").unwrap();
    stage.until_asked(2).await;
    terminal.press(Key::Ctrl('t')).unwrap();
    terminal.wait_for("ctrl+x").unwrap();
    terminal.press(Key::Ctrl('x')).unwrap();
    terminal.wait_for("ctrl+x again stops").unwrap();
    terminal.press(Key::Ctrl('x')).unwrap();
    terminal.press(Key::Escape).unwrap();
    terminal.wait_for("One was stopped.").unwrap();
    let screen = terminal.wait_until("it to be gone", is_alone).unwrap();
    assert!(screen.contains("stopped after") && !screen.contains("resume"), "{screen}");
    terminal.press(Key::Ctrl('t')).unwrap();
    let screen = terminal.wait_for("1 stopped").unwrap();
    assert!(!screen.contains("ailed"), "a stop is no mistake: {screen}");
    terminal.press(Key::Escape).unwrap();
    terminal.wait_for("One was stopped.").unwrap();

    for reply in [job(), silent(), Reply::text("All were stopped.")] {
        stage.model.push(reply);
    }
    say(&terminal, "again");
    terminal.wait_for("1 agent").unwrap();
    stage.until_asked(5).await;
    alt(&terminal, 'x');
    terminal.wait_for("alt+x again stops 1 agent").unwrap();
    alt(&terminal, 'x');
    terminal.wait_for("All were stopped.").unwrap();
    terminal.wait_until("nobody to be at work", is_alone).unwrap();

    let made = [Reply::tool_calls(&[("w", "Write", write)]), Reply::text("It is made.")];
    for reply in made.into_iter().chain([silent(), Reply::text("I go on.")]) {
        stage.model.push(reply);
    }
    say(&terminal, "make it");
    terminal.wait_for("It is made.").unwrap();
    terminal.wait_for("1 agent").unwrap();
    stage.until_asked(9).await;
    say(&terminal, "and now?");
    terminal.wait_for("I go on.").unwrap();
    terminal.wait_until("the reviewer to be gone", is_alone).unwrap();
}

/// F-0629: the steps stand above the prompt with their state, fold to one row in a small window, and go
/// again with the same key.
#[tokio::test(flavor = "multi_thread")]
async fn the_steps_are_shown_and_hidden_with_a_key() {
    let todo = |text: &str, status: &str| json!({"content": text, "status": status});
    let todos = json!({"todos": [todo("Read the code", "completed"), todo("Write it", "in_progress"),
        todo("Test it", "pending")]});
    // Long enough that the list in the conversation is out of sight.
    let long: String = (1..=60).map(|line| format!("- line {line}\n")).collect();
    let stage = Stage::new([Reply::tool_calls(&[("t", "TodoWrite", todos)])]).await;
    // The model is told more than once that something is left to do.
    (0..4).for_each(|_| stage.model.push(Reply::text(&long)));
    let terminal = open(&stage, ASKS, &[]);
    terminal.wait_for("Ask first").unwrap();
    say(&terminal, "go");
    terminal.wait_for("line 60").unwrap();
    terminal.wait_until("the turn to end", |screen| !screen.contains("esc stop")).unwrap();
    assert!(!terminal.screen().contains("Write it"));
    alt(&terminal, 's');
    let screen = terminal.wait_for("○ Test it").unwrap();
    assert!(screen.contains("✓ Read the code") && screen.contains("▸ Write it"), "{screen}");
    terminal.resize(10, 60).unwrap();
    let screen = terminal.wait_for("1 of 3 done   Write it").unwrap();
    assert!(!screen.contains("Test it"), "{screen}");
    terminal.resize(40, 100).unwrap();
    terminal.wait_for("○ Test it").unwrap();
    alt(&terminal, 's');
    terminal.wait_until("the steps to go", |screen| !screen.contains("Test it")).unwrap();
}

/// F-0616: a turn of 30 calls is its prompt, one row that counts the calls, and the answer. A click shows
/// them. Seen whole, each call has all that it printed. The command keeps a view, and the key doesn't.
#[tokio::test(flavor = "multi_thread")]
async fn one_chooses_how_much_one_sees() {
    let stage = Stage::new([]).await;
    let mut calls =
        vec![("run".to_owned(), "Bash", json!({"command": "for n in $(seq 450); do echo row $n; done"}))];
    for n in 1..=28 {
        stage.write(&format!("file{n}"), &format!("inside {n}"));
        let path = stage.project.path().join(format!("file{n}"));
        calls.push((format!("read{n}"), "Read", json!({"file_path": path})));
    }
    let missing = stage.project.path().join("missing");
    calls.push(("missing".to_owned(), "Read", json!({"file_path": missing})));
    let calls: Vec<_> = calls.iter().map(|(id, tool, input)| (&**id, *tool, input.clone())).collect();
    let args = &["--permission-mode", "default", "--allowed-tools", "Bash"];
    stage.model.push(Reply::tool_calls(&calls));
    stage.model.push(Reply::text("All are read."));
    let terminal = open(&stage, args, &[]);
    terminal.wait_until("the session to begin", has_begun).unwrap();
    say(&terminal, "/view focus");
    terminal.wait_for("focus, from now on").unwrap();
    say(&terminal, "go");
    terminal.wait_for("All are read.").unwrap();
    let screen = terminal.wait_for("Worked      30 calls").unwrap();
    let from = screen
        .lines()
        .position(|row| row.marks("go") && row.trim_end().ends_with(" go"))
        .unwrap_or_else(|| panic!("{screen}"));
    let rows: Vec<&str> =
        screen.lines().skip(from + 1).map(str::trim).filter(|row| !row.is_empty()).collect();
    assert!(rows[0].starts_with("Worked ") && rows[0].ends_with("1 failed"), "{screen}");
    assert!(rows.contains(&"All are read."), "{screen}");
    assert!(!screen.contains("file28") && !screen.contains("Run  "), "{screen}");

    // Notes and the receipt come after the answer, and move its rows.
    turn_ends(&terminal);
    click(&terminal, "30 calls");
    terminal.wait_for("file28").unwrap();
    say(&terminal, "/search");
    terminal.wait_for("▸").unwrap();
    terminal.press(Key::Escape).unwrap();
    terminal.wait_for("{ } prompts").unwrap();
    go_up_to(&terminal, "go");
    terminal.press(Key::Enter).unwrap();
    terminal.wait_until("the calls to go", |screen| !screen.contains("file28")).unwrap();
    terminal.press(Key::Escape).unwrap();
    // Esc and the next key together would be another key.
    terminal.wait_until("the prompt to be back", |screen| !screen.contains("{ } prompts")).unwrap();

    alt(&terminal, 'o');
    let screen = terminal.wait_for("normal: ").unwrap();
    assert!(screen.contains("file28") && !screen.contains("inside 28"), "{screen}");
    alt(&terminal, 'o');
    terminal.wait_for("inside 28").unwrap();
    // To the beginning with Ctrl+Home.
    terminal.send(b"\x1b[1;5H").unwrap();
    let screen = terminal.wait_for("row 1\n").unwrap();
    assert!(!screen.contains("more lines"), "{screen}");

    drop(terminal);
    let terminal = open(&stage, &[args, &["--continue"][..]].concat(), &[]);
    let screen = terminal.wait_for("Worked      30 calls").unwrap();
    assert!(!screen.contains("file28"), "{screen}");
}

/// One black point, as any program would save it.
const POINT: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\0\0\0\0:~\x9bU\0\0\0\nIDATx\x9cc`\0\0\0\x02\0\x01H\xaf\xa4q\0\0\0\0IEND\xaeB`\x82";

/// F-0595: two prompts are put aside, one with a picture and a long paste. After a restart they come back,
/// the last one first, with the cursor where it was. What was taken back isn't kept any more.
#[tokio::test(flavor = "multi_thread")]
async fn a_prompt_put_aside_is_there_after_a_restart() {
    let stage = Stage::new([Reply::text("Seen.")]).await;
    let picture = stage.project.path().join("point.png");
    std::fs::write(&picture, POINT).unwrap();
    let terminal = open(&stage, ASKS, &[]);
    terminal.wait_for("Ask first").unwrap();
    terminal.type_text("the first one").unwrap();
    terminal.wait_for_marked("the first one").unwrap();
    terminal.press(Key::Ctrl('s')).unwrap();
    terminal.wait_for("Draft saved").unwrap();

    terminal.type_text("look at ").unwrap();
    terminal.paste(&picture.display().to_string()).unwrap();
    terminal.wait_for("[image point.png]").unwrap();
    let long: String = (1..=20).map(|line| format!("pasted line {line}\n")).collect();
    terminal.paste(&long).unwrap();
    terminal.wait_for("[pasted 20 lines]").unwrap();
    terminal.type_text(" end").unwrap();
    terminal.wait_for(" end").unwrap();
    for _ in 0..4 {
        terminal.press(Key::Left).unwrap();
    }
    terminal.press(Key::Ctrl('s')).unwrap();
    terminal.wait_until("it to go", |screen| !screen.contains("[image")).unwrap();
    // Nobody is asked to wait for the disk, and what follows is no way to leave.
    let drafts = stage.home.path().join("blinkcode/data/drafts");
    let kept = || {
        let files = std::fs::read_dir(&drafts).into_iter().flatten().flatten();
        files.filter(|file| file.path().extension().is_some_and(|end| end == "json")).count()
    };
    terminal.wait_until("both to be kept", |_| kept() == 2).unwrap();
    drop(terminal);

    let terminal = open(&stage, ASKS, &[]);
    terminal.wait_for("You have a saved draft").unwrap();
    terminal.press(Key::Ctrl('s')).unwrap();
    terminal.wait_for("[image point.png]").unwrap();
    terminal.type_text(" the").unwrap();
    terminal.wait_for("the end").unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("Seen.").unwrap();
    let request = stage.asked().last().unwrap().to_string();
    assert!(request.contains("data:image/png;base64,iVBOR"), "{request}");
    assert!(request.contains("pasted line 20") && request.contains("the end"), "{request}");
    terminal.press(Key::Ctrl('s')).unwrap();
    terminal.wait_for_marked("the first one").unwrap();
    terminal.wait_until("none to be kept any more", |_| kept() == 0).unwrap();
    drop(terminal);

    let terminal = open(&stage, ASKS, &[]);
    terminal.wait_for("Ask first").unwrap();
    terminal.press(Key::Ctrl('s')).unwrap();
    terminal.wait_for("No saved draft").unwrap();
}

/// The model was asked exactly this last, once it answered with `answer`.
#[track_caller]
fn assert_asked(stage: &Stage, terminal: &Terminal, answer: &str, words: &str) {
    terminal.wait_for(answer).unwrap();
    assert_said(stage.asked().last().unwrap(), words);
}

/// F-0590, F-0591: Tab completes what comes after a command, and a skill in the middle of a sentence. A
/// path in it opens no list, and Enter sends the sentence as it is.
#[tokio::test(flavor = "multi_thread")]
async fn tab_completes_a_word_after_a_command_and_a_skill_in_a_sentence() {
    let stage = Stage::new([Reply::text("One."), Reply::text("Two.")]).await;
    let skill = |name: &str, what: &str| {
        let file = format!(".claude/skills/{name}/SKILL.md");
        let path = stage.home.path().join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, format!("---\nname: {name}\ndescription: {what}\n---\nDo it.")).unwrap();
    };
    skill("commit", "Writes a commit.");
    skill("deploy", "Brings it out.");
    let terminal = open(&stage, ASKS, &[]);
    terminal.wait_for("Ask first").unwrap();
    // The list has them as soon as they were read.
    terminal.type_text("/dep").unwrap();
    terminal.wait_for("Brings it out.").unwrap();
    terminal.press(Key::Ctrl('u')).unwrap();
    terminal.wait_until("an empty prompt", is_idle).unwrap();

    terminal.type_text("/effort h").unwrap();
    terminal.wait_for("For hard problems").unwrap();
    terminal.press(Key::Tab).unwrap();
    terminal.wait_for_marked("/effort high").unwrap();
    terminal.press(Key::Ctrl('u')).unwrap();
    terminal.wait_until("an empty prompt", is_idle).unwrap();

    terminal.type_text("run the tests, then /com").unwrap();
    terminal.wait_for("Writes a commit.").unwrap();
    terminal.press(Key::Tab).unwrap();
    terminal.wait_for_marked("run the tests, then /commit").unwrap();
    terminal.wait_until("the list to close", |screen| !screen.contains("Writes a commit.")).unwrap();
    terminal.type_text("and look at /tmp/zzz").unwrap();
    let screen = terminal.wait_for("/tmp/zzz").unwrap();
    assert!(!screen.contains("fits") && !screen.contains("Brings it out."), "{screen}");
    terminal.press(Key::Enter).unwrap();
    assert_asked(&stage, &terminal, "One.", "run the tests, then /commit and look at /tmp/zzz");
    // Enter sends what stands there, although a skill would fit.
    terminal.type_text("what does /dep").unwrap();
    terminal.wait_for("Brings it out.").unwrap();
    terminal.press(Key::Enter).unwrap();
    assert_asked(&stage, &terminal, "Two.", "what does /dep");
}

/// F-0641: the pull request of the branch with its checks, and a click opens it. After a turn it is looked
/// at again, and it is gone after the merge. On the main branch nobody asks.
#[tokio::test(flavor = "multi_thread")]
#[cfg(unix)]
async fn the_pull_request_of_the_branch_is_shown_until_it_is_merged() {
    use std::os::unix::fs::PermissionsExt;
    let stage = Stage::new([Reply::text("One."), Reply::text("Two.")]).await;
    let tools = stage.home.path().join("tools");
    std::fs::create_dir_all(&tools).unwrap();
    let put = |name: &str, script: &str| {
        std::fs::write(tools.join(name), script).unwrap();
        std::fs::set_permissions(tools.join(name), std::fs::Permissions::from_mode(0o755)).unwrap();
    };
    put("gh", "#!/bin/sh\necho \"$*\" >> \"$HOME/asked\"\ncat \"$HOME/pull.json\"\n");
    let say_of_it = |state: &str, conclusion: &str| {
        let checks = json!([{"status": "COMPLETED", "conclusion": "SUCCESS"},
            {"status": "IN_PROGRESS", "conclusion": conclusion}]);
        let pull = json!({"number": 1, "state": state, "url": "https://github.com/a/b/pull/1",
            "statusCheckRollup": checks});
        std::fs::write(stage.home.path().join("pull.json"), pull.to_string()).unwrap();
    };
    let path = format!("{}:/usr/bin:/bin", tools.display());
    let on_branch = |name: &str| stage.write(".git/HEAD", &format!("ref: refs/heads/{name}\n"));

    on_branch("main");
    say_of_it("OPEN", "");
    let terminal = open(&stage, ASKS, &[("PATH", &path)]);
    terminal.wait_for("Ask first").unwrap();
    say(&terminal, "go");
    terminal.wait_for("One.").unwrap();
    drop(terminal);
    assert!(!stage.home.path().join("asked").exists());

    on_branch("days");
    let terminal = open(&stage, ASKS, &[("PATH", &path)]);
    terminal.wait_for("#1 1 running").unwrap();
    say_of_it("OPEN", "FAILURE");
    say(&terminal, "go on");
    terminal.wait_for("#1 1 failed").unwrap();
    say_of_it("MERGED", "SUCCESS");
    stage.model.push(Reply::text("Three."));
    say(&terminal, "and now?");
    terminal.wait_for("Three.").unwrap();
    terminal.wait_until("it to go", |screen| !screen.contains("#1")).unwrap();
}

/// Somebody goes on writing while one session ends and the next begins. Every letter is in the next one, in
/// its order.
#[tokio::test(flavor = "multi_thread")]
async fn what_is_typed_while_the_session_changes_is_in_the_next_one() {
    let stage = Stage::new([Reply::text("One.")]).await;
    let terminal = open(&stage, ASKS, &[]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    say(&terminal, "first");
    // No session is left while it works.
    terminal.wait_until("the turn to end", |screen| is_over(screen, "One.")).unwrap();
    for pause in [0, 5, 30] {
        terminal.type_text("/clear").unwrap();
        terminal.wait_for_marked("/clear").unwrap();
        terminal.press(Key::Enter).unwrap();
        // What comes in one piece with Enter is taken for a paste, and that stays in the prompt.
        std::thread::sleep(Duration::from_millis(20));
        let words = "none of these words is lost on the way";
        for word in words.split_inclusive(' ') {
            terminal.type_text(word).unwrap();
            std::thread::sleep(Duration::from_millis(pause));
        }
        terminal.wait_for_marked(words).unwrap();
        terminal.press(Key::Ctrl('c')).unwrap();
        terminal.wait_until("an empty prompt", is_idle).unwrap();
    }
}

/// S24: a program that is open for a week changes its session a hundred times. Each one gives back what it took of the
/// system: the thread that reads the keyboard, and every open file.
#[cfg(target_os = "linux")]
#[tokio::test(flavor = "multi_thread")]
async fn a_session_that_ended_leaves_nothing_open() {
    let stage = Stage::new([]).await;
    let terminal = open(&stage, ASKS, &[]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    let process = format!("/proc/{}", terminal.process_id().unwrap());
    let count = || {
        let names = |folder: &str| std::fs::read_dir(format!("{process}/{folder}")).unwrap().flatten();
        let threads = names("task").filter_map(|task| std::fs::read_to_string(task.path().join("comm")).ok());
        (threads.filter(|name| name.trim() == "keyboard").count(), names("fd").count())
    };
    let clear = || {
        say(&terminal, "/clear");
        std::thread::sleep(Duration::from_millis(400));
        terminal.wait_until("an empty prompt", is_idle).unwrap();
    };
    clear();
    // A session opens its files one after the other, on a busy computer some of them late.
    let counts = (0..20).map(|_| {
        std::thread::sleep(Duration::from_millis(100));
        count().1
    });
    let files = counts.max().unwrap();
    (0..6).for_each(|_| clear());
    assert_eq!(count().0, 1, "one thread reads the keyboard");
    // A connection or a file of the moment comes and goes, on a busy computer several at once. What stays is a leak.
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while count().1 > files + 2 {
        if std::time::Instant::now() > until {
            let open = std::fs::read_dir(format!("{process}/fd")).unwrap().flatten();
            let mut open: Vec<_> = open.filter_map(|file| std::fs::read_link(file.path()).ok()).collect();
            open.sort();
            panic!("{files} files were open, and now {}: {open:#?}", open.len());
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// `/agents` shows the agents that the person has written, before any of them has worked.
#[tokio::test(flavor = "multi_thread")]
async fn the_agents_of_the_person_are_on_a_page() {
    let stage = Stage::new([]).await;
    let file = stage.home.path().join(".claude/agents/critic.md");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, "---\nname: critic\ndescription: Finds faults in a change.\n---\nFind them.")
        .unwrap();
    let given = r#"{"helper": {"description": "Came with the start.", "prompt": "Help."}}"#;
    let terminal = open(&stage, &[ASKS, &["--agents", given]].concat(), &[]);
    terminal.wait_for("Ask first").unwrap();
    // The page reads the files when it opens, so one that is written now is on it.
    std::fs::write(file.with_file_name("late.md"), "---\nname: late\ndescription: Came later.\n---\nWork.")
        .unwrap();
    say(&terminal, "/agents");
    let screen = terminal.wait_for("Finds faults in a change.").unwrap();
    for words in ["critic", "Came later.", "Came with the start.", "explore"] {
        assert!(screen.contains(words), "{words}: {screen}");
    }
    // It has to be read before Enter does something to it.
    std::thread::sleep(std::time::Duration::from_millis(700));
    terminal.press(Key::Enter).unwrap();
    let whole = terminal.wait_for("Find them.").unwrap();
    assert!(whole.contains("critic.md"), "{whole}");
}

/// F-0160: an agent is made on the page, works in the same session, and can be deleted and put back.
#[tokio::test(flavor = "multi_thread")]
async fn an_agent_is_made_and_works_in_the_same_session() {
    let stage = Stage::new([]).await;
    let terminal = open(&stage, ASKS, &[]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    say(&terminal, "/agents");
    terminal.wait_for("explore").unwrap();
    terminal.type_text("n").unwrap();
    terminal.wait_for("Write it yourself").unwrap();
    // It has to be read before Enter does something to it.
    let enter = || {
        std::thread::sleep(std::time::Duration::from_millis(700));
        terminal.press(Key::Enter).unwrap();
    };
    terminal.press(Key::Down).unwrap();
    terminal.wait_for_marked("Write it yourself").unwrap();
    enter();
    terminal.wait_for("Told").unwrap();
    for (title, words, row) in [
        ("Its name", "critic", 1),
        ("What it is for", "Finds faults.", 2),
        ("What it is told", "Find them.", 6),
    ] {
        enter();
        terminal.wait_for(title).unwrap();
        terminal.type_text(words).unwrap();
        terminal.wait_for(words).unwrap();
        terminal.press(Key::Enter).unwrap();
        terminal.wait_for("New agent").unwrap();
        let down = if row == 6 { 4 } else { 1 };
        (0..down).for_each(|_| terminal.press(Key::Down).unwrap());
    }
    terminal.wait_for_marked("Write it").unwrap();
    enter();
    terminal.wait_for("Yours").unwrap();
    let file = stage.home.path().join("blinkcode/agents/critic.md");
    let text = "---\nname: critic\ndescription: Finds faults.\n---\n\nFind them.\n";
    assert_eq!(std::fs::read_to_string(&file).unwrap(), text);

    close_the_page(&terminal);
    let call = json!({"description": "look", "prompt": "Look.", "subagent_type": "critic"});
    stage.model.push(Reply::tool_calls(&[("c", "Task", call)]));
    stage.model.push(Reply::text("No faults."));
    stage.model.push(Reply::text("All is well."));
    say(&terminal, "Is it good?");
    terminal.wait_for("All is well.").unwrap();
    assert!(stage.asked().iter().any(|request| request["messages"].to_string().contains("Find them.")));
    turn_ends(&terminal);

    say(&terminal, "/agents");
    terminal.wait_for_marked("critic").unwrap();
    terminal.type_text("d").unwrap();
    terminal.wait_for("d again deletes").unwrap();
    assert!(file.exists());
    terminal.type_text("d").unwrap();
    terminal.wait_for("Deleted: critic").unwrap();
    assert!(!file.exists());
    terminal.type_text("u").unwrap();
    terminal.wait_until("it to be back", |screen| !screen.contains("Deleted")).unwrap();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
}

/// F-0160: the model of the session makes a draft from a sentence, with one request that holds nothing else. It is a file
/// only after the person has seen it.
#[tokio::test(flavor = "multi_thread")]
async fn a_sentence_becomes_an_agent() {
    let stage = Stage::new([]).await;
    let terminal = open(&stage, ASKS, &[]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    say(&terminal, "/agents");
    terminal.wait_for("explore").unwrap();
    terminal.type_text("n").unwrap();
    terminal.wait_for_marked("Describe it").unwrap();
    // It has to be read before Enter does something to it.
    let enter = || {
        std::thread::sleep(std::time::Duration::from_millis(700));
        terminal.press(Key::Enter).unwrap();
    };
    enter();
    terminal.wait_for("What should it do?").unwrap();
    assert!(stage.asked().is_empty());
    let draft = json!({"name": "link-checker", "description": "Checks links.", "tools": ["Read", "WebFetch"],
                       "prompt": "Open each link."});
    stage.model.push(Reply::text(&format!("```json\n{draft}\n```")));
    terminal.type_text("Check the links in my documents").unwrap();
    terminal.wait_for("in my documents").unwrap();
    // Right behind so many letters it would be a line of a paste.
    enter();
    let form = terminal.wait_for("Open each link.").unwrap();
    assert!(form.contains("link-checker") && form.contains("Read, WebFetch"), "{form}");
    let asked = stage.asked();
    let [request] = &asked[..] else { panic!("{asked:?}") };
    assert!(request["messages"].to_string().contains("Check the links in my documents"));
    assert!(
        request["messages"].as_array().unwrap().len() == 1 && request.get("tools").is_none(),
        "{request}"
    );

    let file = stage.home.path().join("blinkcode/agents/link-checker.md");
    assert!(!file.exists());
    (0..6).for_each(|_| terminal.press(Key::Down).unwrap());
    terminal.wait_for_marked("Write it").unwrap();
    enter();
    terminal.wait_for("Yours").unwrap();
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("tools: Read, WebFetch\n") && text.ends_with("Open each link.\n"), "{text}");
}

/// The log of the screen is for us. When it can't be written, as after one start with `sudo`, the program works all the
/// same.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_log_that_cannot_be_written_stops_nobody() {
    let stage = Stage::new([Reply::text("Hello.")]).await;
    // Nobody can open a folder to write into it, whoever they are.
    std::fs::create_dir_all(stage.home.path().join("blinkcode/data/logs/screen.log")).unwrap();
    let terminal = open(&stage, ASKS, &[]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    say(&terminal, "hi");
    terminal.wait_for("Hello.").unwrap();
    assert_eq!(leave(terminal), 0);
}

/// 3W4: names stand as in a dictionary, whatever letters of them are capitals. The list behind a slash has the same
/// order.
#[tokio::test(flavor = "multi_thread")]
async fn a_capital_letter_moves_no_skill_to_the_top() {
    let stage = Stage::new([]).await;
    for name in ["Wrong-Name", "accessibility", "zebra", "Mail"] {
        let file = stage.home.path().join(format!(".claude/skills/{name}/SKILL.md"));
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, format!("---\ndescription: About {name}.\n---\nDo it.")).unwrap();
    }
    let terminal = open(&stage, ASKS, &[]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    let in_order = |screen: &str| {
        let at = |name: &str| screen.lines().position(|row| row.contains(&format!("/{name} ")));
        let places = ["accessibility", "Mail", "Wrong-Name", "zebra"].map(at);
        places.iter().all(Option::is_some) && places.is_sorted()
    };
    say(&terminal, "/skills");
    terminal.wait_until("the page in order", in_order).unwrap();
    terminal.press(Key::Escape).unwrap();
    assert_eq!(leave(terminal), 0);
}
