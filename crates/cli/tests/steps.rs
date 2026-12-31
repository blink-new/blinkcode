//! What the agent shows and asks while it works, at the real program in a terminal.

#![allow(clippy::unwrap_used, reason = "a test that can't start its program should fail")]

mod support;

use blinkcode_testkit::{Answers, Key, Reply, Terminal, TerminalOptions};
use serde_json::{Value, json};
use support::*;

fn open(stage: &Stage) -> Terminal {
    let given = stage.command(&[]);
    let env = given.as_std().get_envs();
    let options = TerminalOptions {
        program: env!("CARGO_BIN_EXE_blinkcode").into(),
        args: Vec::new(),
        cwd: stage.project.path().into(),
        env: env
            .filter_map(|(name, value)| Some((name.to_str()?.to_owned(), value?.to_str()?.to_owned())))
            .collect(),
        rows: 40,
        cols: 100,
    };
    Terminal::start_with(options, Answers::modern("rgb:d9/dc/e3", "rgb:0e/10/15")).unwrap()
}

fn say(terminal: &Terminal, text: &str) {
    terminal.wait_for("Ask for anything").unwrap();
    terminal.type_text(text).unwrap();
    terminal.wait_for(&format!("› {text}")).unwrap();
    terminal.press(Key::Enter).unwrap();
}

/// A question takes no key before the person had a moment to see it. Then its first choice is
/// marked.
fn wait_for_question(terminal: &Terminal, text: &str) {
    terminal.wait_until(text, |screen| screen.contains(text) && screen.contains("› 1  ")).unwrap();
}

fn call(stage: &Stage, id: &str, name: &str, input: Value) {
    stage.model.push(Reply::tool_calls(&[(id, name, input)]));
}

/// F-0556: one list that changes. A question holds each state on the screen, so nothing hangs on
/// the speed of the machine.
#[tokio::test(flavor = "multi_thread")]
async fn the_list_of_steps_follows_the_work() {
    let stage = Stage::new([]).await;
    let steps = |first: &str, second: &str| json!({"todos": [{"content": "Read the code", "status": first}, {"content": "Write it", "status": second}]});
    let go_on = |text: &str| json!({"questions": [{"question": text, "options": [{"label": "Yes"}, {"label": "No"}]}]});
    call(&stage, "c1", "TodoWrite", steps("in_progress", "pending"));
    call(&stage, "c2", "AskUserQuestion", go_on("Shall I write?"));
    call(&stage, "c3", "TodoWrite", steps("completed", "in_progress"));
    call(&stage, "c4", "AskUserQuestion", go_on("Is it right?"));
    call(&stage, "c5", "TodoWrite", steps("completed", "completed"));
    stage.model.push(Reply::text("All done."));
    let terminal = open(&stage);
    say(&terminal, "do it");

    wait_for_question(&terminal, "Shall I write?");
    let screen = terminal.screen();
    assert!(screen.contains("▸ Read the code") && screen.contains("○ Write it"), "{screen}");
    terminal.type_text("1").unwrap();
    wait_for_question(&terminal, "Is it right?");
    let screen = terminal.screen();
    assert!(screen.contains("✓ Read the code") && screen.contains("▸ Write it"), "{screen}");
    assert!(!screen.contains("▸ Read the code"), "it is one list, and not one for each change: {screen}");
    terminal.type_text("1").unwrap();
    terminal.wait_for("All done.").unwrap();
    let screen = terminal.screen();
    assert!(screen.contains("✓ Read the code") && screen.contains("✓ Write it"), "{screen}");
}

/// F-0557: the second choice, several of them, and an answer nobody offered.
#[tokio::test(flavor = "multi_thread")]
async fn a_question_takes_a_choice_several_or_own_words() {
    let stage = Stage::new([]).await;
    let choices = |labels: &[&str]| labels.iter().map(|label| json!({"label": label})).collect::<Vec<_>>();
    let questions = json!({"questions": [
        {"question": "Which color?", "options": choices(&["Red", "Blue"])},
        {"question": "Which sizes?", "options": choices(&["Small", "Medium", "Large"]), "multiSelect": true},
        {"question": "Until when?", "options": choices(&["Today", "Tomorrow"])},
    ]});
    call(&stage, "c1", "AskUserQuestion", questions);
    stage.model.push(Reply::text("Thank you."));
    let terminal = open(&stage);
    say(&terminal, "make shirts");

    wait_for_question(&terminal, "Which color?");
    terminal.type_text("2").unwrap();
    wait_for_question(&terminal, "Which sizes?");
    terminal.type_text("1").unwrap();
    terminal.wait_for("✓ Small").unwrap();
    terminal.type_text("3").unwrap();
    terminal.wait_for("✓ Large").unwrap();
    terminal.press(Key::Enter).unwrap();
    wait_for_question(&terminal, "Until when?");
    terminal.type_text("before the party").unwrap();
    terminal.wait_for("3  before the party").unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("Thank you.").unwrap();

    let told = "Which color?\n→ Blue\nWhich sizes?\n→ Small, Large\nUntil when?\n→ before the party";
    assert_eq!(last_text(&stage.asked()[1]), told);
}

/// Edits of one answer are made in order, each on what the one before left, also several calls for
/// one file and a list in one call. One that doesn't fit changes nothing and holds up no other.
#[tokio::test]
async fn several_edits_of_one_answer_are_made_in_order() {
    let stage = Stage::new([]).await;
    let (a, b) = (stage.write("a.txt", "one\ntwo\nthree\n"), stage.write("b.txt", "one\n"));
    let edit = |path: &std::path::Path, old: &str, new: &str| json!({"file_path": path, "old_string": old, "new_string": new});
    let read = |path: &std::path::Path| json!({"file_path": path});
    stage.model.push(Reply::tool_calls(&[("r1", "Read", read(&a)), ("r2", "Read", read(&b))]));
    let list = json!({"file_path": a, "edits": [
        {"old_string": "4\n", "new_string": "4\nfive\n"}, {"old_string": "five", "new_string": "5"}]});
    stage.model.push(Reply::tool_calls(&[
        ("e1", "Edit", edit(&a, "one\ntwo", "1\n2")),
        ("e2", "Edit", edit(&a, "2\nthree\n", "2\n3\n4\n")),
        ("e3", "Edit", edit(&a, "nowhere", "x")),
        ("e4", "Edit", edit(&b, "one", "1")),
        ("e5", "Edit", list),
    ]));
    stage.model.push(Reply::text("Done."));
    let ended = stage.run(&["-p", "go", "--permission-mode", "acceptEdits"]).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    assert_eq!((stage.read("a.txt"), stage.read("b.txt")), ("1\n2\n3\n4\n5\n".into(), "1\n".into()));
    let asked = stage.asked().pop().unwrap();
    let results = asked["messages"].as_array().unwrap().iter().filter(|one| one["role"] == "tool");
    let results: Vec<String> = results.map(text_of).collect();
    assert!(results[4].contains("old_string is not in"), "{results:?}");
    assert_eq!(results[2..].iter().filter(|text| text.starts_with("Edited ")).count(), 4, "{results:?}");
}

/// What the benchmark compares: other words that should lead to fewer answers. Without the
/// variable nothing of them is sent.
#[tokio::test]
async fn words_that_are_measured_are_sent_only_when_asked_for() {
    let words = [
        ("many-edits", "every answer costs the person seconds"),
        ("only-lists", "Change a file, all places at once."),
        ("try-together", "put every case that could matter into one script"),
        ("check-along", "Put an edit and the call that checks it in one answer"),
        ("edit-list", "Make all changes to a file in one call"),
        ("larger-reads", "read a file whole or one large part of it"),
        ("larger-reads", "not `cat`, `sed -n` or `head`"),
    ];
    for asked in [
        "",
        "many-edits",
        "edit-list",
        "larger-reads",
        "check-along",
        "only-lists,try-together",
        "larger-reads,many-edits,edit-list,check-along",
    ] {
        let stage = Stage::new([Reply::text("ok")]).await;
        let mut command = stage.command(&["-p", "go"]);
        command.env("BLINKCODE_MEASURE", asked);
        assert_eq!(stage.end(command, None).await.code, Some(0));
        let sent = stage.asked()[0].to_string();
        for (name, words) in words {
            assert_eq!(sent.contains(words), asked.contains(name), "{asked:?}: {words}");
        }
        assert!(sent.len() < 8_000, "{asked:?}: {} bytes", sent.len());
    }
}

/// Where only the list is shown, a call in the usual form still works.
#[tokio::test]
async fn an_edit_that_shows_only_lists_takes_both_forms() {
    let stage = Stage::new([]).await;
    let a = stage.write("a.txt", "one\ntwo\n");
    stage.model.push(Reply::tool_calls(&[("r", "Read", json!({"file_path": a}))]));
    let list = json!([{"old_string": "one", "new_string": "1"}, {"old_string": "two", "new_string": "2"}]);
    stage.model.push(Reply::tool_calls(&[
        ("e1", "Edit", json!({"file_path": a, "edits": list})),
        ("e2", "Edit", json!({"file_path": a, "old_string": "2", "new_string": "3"})),
    ]));
    stage.model.push(Reply::text("Done."));
    let mut command = stage.command(&["-p", "go", "--permission-mode", "acceptEdits"]);
    command.env("BLINKCODE_MEASURE", "only-lists");
    assert_eq!(stage.end(command, None).await.code, Some(0));
    assert_eq!(stage.read("a.txt"), "1\n3\n");
    let tools = stage.asked()[0]["tools"].as_array().unwrap().clone();
    let edit = tools.iter().find(|tool| tool["function"]["name"] == "Edit").unwrap();
    let shown = edit["function"]["parameters"]["properties"].as_object().unwrap();
    assert_eq!(shown.keys().collect::<Vec<_>>(), ["file_path", "edits"], "{edit}");
}
