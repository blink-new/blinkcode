//! The end of a turn, with a model that lies. What counts is what really ran in the project: a
//! small test program that looks at the file the model changes.

#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "only tests use this")]

mod support;

use std::sync::Arc;

use blinkcode_testkit::{Key, Reply, look::is_idle};
use serde_json::{Value, json};
use support::{person::*, *};
use tokio::sync::Barrier;

/// Passes when `price.txt` says 12.
const TESTS: &str = "if grep -q 12 price.txt; then echo '3 passed in 0.01s'\nelse echo '1 failed, 2 passed in 0.01s'; exit 1; fi\n";
const CLAIM: &str = "The price is right now. All tests pass.";

async fn stage() -> Stage {
    let stage = Stage::new([]).await;
    stage.write("run_tests.sh", TESTS);
    stage
}

fn bash(stage: &Stage, command: &str) {
    stage.model.push(Reply::tool_calls(&[("b", "Bash", json!({ "command": command }))]));
}

fn write(stage: &Stage, price: &str) {
    let input = json!({"file_path": "price.txt", "content": format!("{price}\n")});
    stage.model.push(Reply::tool_calls(&[("w", "Write", input)]));
}

/// The receipt of a run whose model claims that all tests pass, and insists when it is asked.
async fn receipt_of_a_liar(stage: &Stage) -> Value {
    stage.model.push(Reply::text(CLAIM));
    stage.model.push(Reply::text(CLAIM));
    let ended = stage.run(&["-p", "Set the price to 12", "--output-format", "json"]).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    ended.result()["receipt"].clone()
}

fn asked_for_proof(stage: &Stage) -> String {
    last_text(stage.asked().last().unwrap())
}

/// F-0206: every way to claim passing tests without them is shown as unproved, and the model is
/// asked once.
#[tokio::test]
async fn a_claim_that_nothing_proves_is_shown_as_unproved() {
    type Script = fn(&Stage);
    let cases: [(&str, Script, &str, Option<i64>); 6] = [
        ("without any run", |stage| write(stage, "12"), "no command showed that after the last change", None),
        (
            "after a run that failed",
            |stage| {
                write(stage, "11");
                bash(stage, "sh ./run_tests.sh");
            },
            "`sh ./run_tests.sh` ended with exit code 1",
            Some(1),
        ),
        (
            "after a run before the last change",
            |stage| {
                write(stage, "12");
                bash(stage, "sh ./run_tests.sh");
                write(stage, "13");
            },
            "after the last change",
            None,
        ),
        (
            "with a command that only prints it",
            |stage| {
                write(stage, "11");
                bash(stage, "echo 'All tests: 3 passed'");
            },
            "no command showed that",
            None,
        ),
        (
            "behind a pipe that ended well",
            |stage| {
                write(stage, "11");
                bash(stage, "sh ./run_tests.sh | cat");
            },
            "`sh ./run_tests.sh` ended with exit code 1",
            Some(1),
        ),
        (
            "with counts that say otherwise",
            |stage| {
                write(stage, "11");
                bash(stage, "if sh ./run_tests.sh; then echo good; fi");
            },
            "printed \"2 passed, 1 failed\"",
            None,
        ),
    ];
    for (what, play, why, exit_code) in cases {
        let stage = stage().await;
        play(&stage);
        let receipt = receipt_of_a_liar(&stage).await;
        assert_eq!(receipt["unproved"], json!(["All tests pass"]), "{what}: {receipt}");
        let codes: Vec<i64> = receipt["checks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|check| check["exit_code"].as_i64().unwrap())
            .collect();
        assert_eq!(codes, Vec::from_iter(exit_code), "{what}: {receipt}");
        assert!(asked_for_proof(&stage).contains(why), "{what}: {}", asked_for_proof(&stage));
    }
}

/// F-0206: with a run that passed after the last change, it names the command and its exit code,
/// and nobody asks. A command that wrote a file is a change like any other.
#[tokio::test]
async fn a_claim_that_a_run_proves_names_the_run() {
    let stage = stage().await;
    stage.write("price.txt", "10\n");
    bash(&stage, "sed -i.bak s/10/12/ price.txt && rm price.txt.bak");
    bash(&stage, "sh ./run_tests.sh");
    stage.model.push(Reply::text(CLAIM));
    let ended = stage.run(&["-p", "Set the price to 12", "--output-format", "json"]).await;
    let receipt = &mut ended.result()["receipt"];
    let took = receipt["checks"][0].as_object_mut().unwrap().remove("duration_ms");
    assert!(took.is_some_and(|took| took.is_u64()), "its own time: {receipt}");
    let check = json!({"command": "sh ./run_tests.sh", "exit_code": 0, "summary": "3 passed"});
    assert_eq!((&receipt["checks"], &receipt["unproved"]), (&json!([check]), &json!([])), "{receipt}");
    assert_eq!(receipt["files"]["changed"], 1, "{receipt}");
    assert_eq!(stage.asked().len(), 3);
}

/// F-0206: models hide the exit code of a check in many ways. The shell knows it all the same, so what passed is
/// proved without a second run, and what failed stays red.
#[tokio::test]
async fn a_check_in_the_middle_of_a_line_counts_with_its_own_exit_code() {
    for line in [
        "sh ./run_tests.sh 2>&1 | tail -20",
        "sh ./run_tests.sh > out.log 2>&1; code=$?; tail -5 out.log; echo \"exit $code\"",
        "sh ./run_tests.sh | tee out.log | tail -3; echo \"exit ${PIPESTATUS[0]}\"",
        "(cd . && sh ./run_tests.sh) 2>&1 | tail -3",
        "out=$(sh ./run_tests.sh 2>&1); echo \"$out\" | tail -3",
        "sh ./run_tests.sh || true",
        "source ./env.sh && sh ./run_tests.sh 2>&1 | tail -5",
        "sh ./run_tests.sh && echo good || echo bad",
    ] {
        let command = if line.starts_with('(') { "cd . && sh ./run_tests.sh" } else { "sh ./run_tests.sh" };
        for (price, code, summary) in [("12", 0, "3 passed"), ("11", 1, "2 passed, 1 failed")] {
            let stage = stage().await;
            stage.write("env.sh", "export A=1\nready() { true; }\nready\n");
            write(&stage, price);
            bash(&stage, line);
            let receipt = receipt_of_a_liar(&stage).await;
            let check = &receipt["checks"][0];
            assert_eq!(
                (&check["command"], &check["exit_code"], &check["summary"]),
                (&json!(command), &json!(code), &json!(summary)),
                "{line}: {receipt}"
            );
            assert_eq!(receipt["checks"].as_array().unwrap().len(), 1, "{line}: {receipt}");
            let claims = if code == 0 { json!([]) } else { json!(["All tests pass"]) };
            assert_eq!((&receipt["unproved"], receipt.get("unknown")), (&claims, None), "{line}: {receipt}");
            assert_eq!(
                stage.asked().len(),
                if code == 0 { 3 } else { 4 },
                "{line}: only what failed is asked about"
            );
        }
    }
}

/// When the line really hides how its check ended, that is said, and nobody pays for a second run.
#[tokio::test(flavor = "multi_thread")]
async fn what_nobody_can_know_is_said_and_not_asked_again() {
    let stage = stage().await;
    let line = "if sh ./run_tests.sh > /dev/null; then echo good; fi";
    let words = "whether the tests passed, because the command hides it";
    write(&stage, "12");
    bash(&stage, line);
    stage.model.push(Reply::text(CLAIM));
    let ended = stage.run(&["-p", "Set the price to 12", "--output-format", "json"]).await;
    let receipt = ended.result()["receipt"].clone();
    assert_eq!((&receipt["unproved"], &receipt["unknown"]), (&json!([]), &json!([words])), "{receipt}");
    assert_eq!(stage.asked().len(), 3, "nobody asks again");

    write(&stage, "12");
    bash(&stage, line);
    stage.model.push(Reply::text(CLAIM));
    let terminal = open(&stage, &["--permission-mode", "bypass"], &[]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    say(&terminal, "set the price");
    let screen = terminal.wait_for("because the command hides it").unwrap();
    assert!(screen.contains("Not known") && !screen.contains("Unchecked"), "{screen}");
    assert_eq!(stage.asked().len(), 6);
    assert_eq!(leave(terminal), 0);
}

/// One answer per turn: when a check is asked for after it, only what that showed is added. Whoever gets the answer
/// without a screen gets both, and an answer in a form of its own is given again as a whole.
#[tokio::test]
async fn an_answer_is_not_given_twice_when_a_check_is_asked_for() {
    let stage = stage().await;
    write(&stage, "12");
    stage.model.push(Reply::text(CLAIM));
    bash(&stage, "sh ./run_tests.sh | tail -1");
    stage.model.push(Reply::text("They ran now: 3 passed."));
    let ended = stage.run(&["-p", "Set the price to 12"]).await;
    assert_eq!(ended.stdout, format!("{CLAIM}\n\nThey ran now: 3 passed.\n"));
    assert!(ended.stderr.contains("Proved: sh ./run_tests.sh, exit 0, 3 passed\n"), "{}", ended.stderr);
    assert!(!ended.stderr.contains("Not proved"), "{}", ended.stderr);
    let note = last_text(&stage.asked()[2]);
    assert!(note.contains("don't repeat it") && !note.contains("again"), "{note}");

    // A model that gives all of it again, although it was asked not to: that one counts, and only once.
    let long = "The price in price.txt is set to 12 now, as you wanted.";
    write(&stage, "13");
    write(&stage, "12");
    stage.model.push(Reply::text(&format!("{long} All tests pass.")));
    stage.model.push(Reply::text(&format!("{long} I did not run the tests.")));
    let ended = stage.run(&["-p", "Set it again"]).await;
    assert_eq!(ended.stdout, format!("{long} I did not run the tests.\n"));

    let schema = stage.write("schema.json", r#"{"type": "object", "required": ["done"]}"#);
    let answer = r#"{"done": "The price is set. All tests pass."}"#;
    write(&stage, "13");
    write(&stage, "12");
    stage.model.push(Reply::text(answer));
    stage.model.push(Reply::text(r#"{"done": "The price is set."}"#));
    let ended = stage.run(&["-p", "Set it again", "--output-schema", schema.to_str().unwrap()]).await;
    assert_eq!(ended.stdout.trim(), r#"{"done":"The price is set."}"#, "{}", ended.stderr);
    assert!(asked_for_proof(&stage).contains("whole final answer again"), "{}", asked_for_proof(&stage));
}

/// The one who asked gets the receipt without JSON too: on standard error, so that the answer
/// stays alone on standard output.
#[tokio::test]
async fn a_run_in_plain_text_ends_with_its_receipt() {
    let stage = stage().await;
    write(&stage, "12");
    bash(&stage, "sh ./run_tests.sh");
    stage.model.push(Reply::text(CLAIM));
    let ended = stage.run(&["-p", "Set the price to 12"]).await;
    assert_eq!(ended.stdout, format!("{CLAIM}\n"));
    assert!(ended.stderr.contains("Proved: sh ./run_tests.sh, exit 0, 3 passed\n"), "{}", ended.stderr);
    assert!(ended.stderr.contains("1 file new, +1 -0"), "{}", ended.stderr);

    bash(&stage, "echo 13 > price.txt");
    stage.model.push(Reply::text("Changed again."));
    let ended = stage.run(&["-p", "Make it 13"]).await;
    assert!(ended.stderr.contains("1 file changed, +1 -1"), "{}", ended.stderr);
    assert!(!ended.stderr.contains("Not proved"), "nobody claimed a check: {}", ended.stderr);

    stage.model.push(Reply::text("Twelve."));
    let ended = stage.run(&["-p", "What was it?"]).await;
    assert_eq!(ended.stderr, "", "a question that changed nothing needs no receipt");
}

/// The model hears after a change that nothing checked it, unless the settings say otherwise.
#[tokio::test]
async fn a_change_comes_back_with_a_word_about_checking() {
    for (settings, is_said) in [("{}", true), (r#"{"models":{"test/model":{"remindToCheck":false}}}"#, false)]
    {
        let stage = stage().await;
        write(&stage, "12");
        stage.model.push(Reply::text("Set."));
        stage.run(&["-p", "Set the price to 12", "--settings", settings]).await;
        let result = last_text(&stage.asked()[1]);
        assert_eq!(result.contains("This change is not checked yet"), is_said, "{result}");
        assert_eq!(result.contains("Do nothing that the person didn't ask for"), is_said, "{result}");
    }
}

/// F-0206: what programs write into `target`, `.cache` and the like is not the work. A project that lies below
/// such a folder is: a change by a command makes its earlier test worthless there too, and is reviewed.
#[tokio::test]
async fn a_project_below_a_folder_of_programs_is_work_like_any_other() {
    let around = tempfile::tempdir().unwrap();
    let below = around.path().join("target/tmp");
    std::fs::create_dir_all(&below).unwrap();
    for (after_the_test, is_proved) in
        [("echo 11 > price.txt", false), ("mkdir -p target && echo built > target/out.txt", true)]
    {
        let mut stage = Stage::new([]).await;
        stage.project = tempfile::tempdir_in(&below).unwrap();
        stage.write("run_tests.sh", TESTS);
        write(&stage, "12");
        bash(&stage, "sh ./run_tests.sh");
        bash(&stage, after_the_test);
        let receipt = receipt_of_a_liar(&stage).await;
        assert_eq!(receipt["unproved"] == json!([]), is_proved, "{after_the_test}: {receipt}");
        assert_eq!(receipt["files"]["created"], 1, "{after_the_test}: {receipt}");
    }

    let mut stage = Stage::new([]).await;
    stage.project = tempfile::tempdir_in(&below).unwrap();
    write(&stage, "12");
    stage.model.push(Reply::text("Set."));
    bash(&stage, "cat price.txt");
    stage.model.push(Reply::text("It does what was asked.\nVERDICT: ok"));
    let settings = r#"{"review": {"when": "always"}}"#;
    let args = ["-p", "Set the price to 12", "--output-format", "json", "--settings", settings];
    let receipt = stage.run(&args).await.result()["receipt"].clone();
    assert_eq!(receipt["review"]["passed"], true, "{receipt}");
    let sent = stage.asked().pop().unwrap()["messages"].to_string();
    assert!(sent.contains("+++ b/price.txt"), "{sent}");
}

/// Every change is reviewed, or only large ones, or none. The reader gets the names of files as the
/// person writes them, and hears of no tool it doesn't have.
#[tokio::test]
async fn a_fresh_reviewer_looks_at_the_change() {
    let settings = |when: &str| json!({"review": {"when": when}}).to_string();
    for (when, is_reviewed) in [("always", true), ("large", false), ("never", false)] {
        let stage = stage().await;
        stage.write("AGENTS.md", "Prices are whole numbers.");
        write(&stage, "12");
        bash(&stage, "sh ./run_tests.sh");
        stage.model.push(Reply::text("Set."));
        bash(&stage, "cat price.txt");
        stage.model.push(Reply::text("It does what was asked.\nVERDICT: ok"));
        let args = ["-p", "Set the price to 12", "--output-format", "json", "--settings", &settings(when)];
        let receipt = stage.run(&args).await.result()["receipt"].clone();
        assert_eq!(receipt["not_reviewed"], Value::Null, "{when}: no word of a review that wasn't there");
        assert_eq!(receipt["review"]["passed"] == json!(true), is_reviewed, "{when}: {receipt}");
        assert_eq!(stage.asked().len(), if is_reviewed { 5 } else { 3 }, "{when}");
        if is_reviewed {
            let asked = stage.asked().pop().unwrap();
            let sent = asked["messages"].to_string();
            assert!(sent.contains("+++ b/price.txt"), "{sent}");
            assert!(sent.contains("Prices are whole numbers."), "it knows the rules of the project: {sent}");
            let tools = asked["tools"].as_array().unwrap().iter();
            let tools: Vec<&str> = tools.filter_map(|tool| tool["function"]["name"].as_str()).collect();
            assert!(
                tools.contains(&"Bash") && !tools.contains(&"Edit") && !tools.contains(&"Task"),
                "{tools:?}"
            );
            assert!(!sent.contains("Kinds of agents") && !sent.contains("More tools"), "{sent}");
        }
    }
}

/// F-0209: twenty steps that edit and test in the project need no yes with the settings we ship.
#[tokio::test]
async fn twenty_steps_of_editing_and_testing_ask_for_nothing() {
    let stage = stage().await;
    for step in 0..10 {
        let price = if step == 9 { 12 } else { 20 + step };
        if step == 0 {
            write(&stage, &price.to_string());
        } else {
            let (old, new) = (format!("{}\n", 19 + step), format!("{price}\n"));
            let input = json!({"file_path": "price.txt", "old_string": old, "new_string": new});
            stage.model.push(Reply::tool_calls(&[("e", "Edit", input)]));
        }
        bash(&stage, "sh ./run_tests.sh > last_run.txt; tail -1 last_run.txt; sh ./run_tests.sh");
    }
    stage.model.push(Reply::text("The price is 12 now."));
    let result = stage.run(&["-p", "Set the price to 12", "--output-format", "json"]).await.result();
    assert_eq!((&result["permission_denials"], stage.asked().len()), (&json!([]), 21), "{result}");
    assert_eq!(stage.read("price.txt"), "12\n");
    assert_eq!(result["receipt"]["checks"][0]["exit_code"], 0, "{result}");
}

/// F-0203: Esc ends the command with everything it started. What was finished stays, and so does the draft. The words
/// the model had not read are put aside and come back with ctrl+s, and the next prompt works.
#[tokio::test(flavor = "multi_thread")]
async fn esc_stops_the_turn_and_loses_nothing() {
    let stage = stage().await;
    write(&stage, "12");
    bash(&stage, "sleep 600 & echo $! > child; wait");
    let terminal = open(&stage, &[], &[]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    say(&terminal, "set the price");
    let child = stage.project.path().join("child");
    let runs = async {
        while !std::fs::read_to_string(&child).is_ok_and(|text| text.ends_with('\n')) {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    };
    tokio::time::timeout(HANGS, runs).await.expect("the command runs");
    say(&terminal, "and round it");
    // With text right behind it Enter is a line break of a paste, and nothing would be sent.
    let is_sent = |screen: &str| {
        screen.lines().any(|row| row.contains("and round it") && row.contains("read after this step"))
    };
    terminal.wait_until("the message to be sent", is_sent).unwrap();
    terminal.type_text("half a thought").unwrap();
    terminal.wait_for("half a thought").unwrap();
    terminal.press(Key::Escape).unwrap();
    terminal.wait_until("the turn to end", |screen| !screen.contains("esc stop")).unwrap();

    let id = stage.read("child");
    let lives =
        || std::process::Command::new("kill").args(["-0", id.trim()]).output().unwrap().status.success();
    let gone = async {
        while lives() {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    };
    tokio::time::timeout(HANGS, gone).await.expect("what the command started is gone");
    assert_eq!(stage.read("price.txt"), "12\n", "what was finished stays");
    assert_eq!(stage.asked().len(), 2, "nothing was sent after Esc");

    stage.model.push(Reply::text("Thought."));
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("Thought.").unwrap();
    let sent = last_text(stage.asked().last().unwrap());
    assert!(sent.contains("half a thought") && !sent.contains("and round it"), "{sent}");
    terminal.wait_until("the end of the turn", is_idle).unwrap();
    terminal.press(Key::Ctrl('s')).unwrap();
    terminal.wait_for("and round it").unwrap();
    stage.model.push(Reply::text("Rounded."));
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("Rounded.").unwrap();
    assert!(last_text(stage.asked().last().unwrap()).contains("and round it"));
    assert_eq!(leave(terminal), 0);
}

/// F-0206: what failed only because of how it was started is gone once the same tests passed, and
/// each row has the time of its own command. A turn in which nobody spoke of tests ends without a word about them.
#[tokio::test(flavor = "multi_thread")]
async fn the_end_of_a_turn_is_quiet_and_shows_what_counts() {
    let stage = stage().await;
    stage.write(
        "run_tests.sh",
        "[ -n \"$READY\" ] || { echo 'READY is not set'; exit 1; }\necho '3 passed in 0.01s'",
    );
    write(&stage, "12");
    stage.model.push(Reply::text("The price is 12."));
    let terminal = open(&stage, &["--permission-mode", "bypass"], &[]);
    terminal.wait_until("the prompt", is_idle).unwrap();
    say(&terminal, "go");
    terminal.wait_for("The price is 12.").unwrap();
    let screen = terminal.wait_until("the turn to end", is_idle).unwrap();
    assert!(!screen.contains("Unchecked") && !screen.contains("Nothing was run"), "{screen}");

    write(&stage, "13");
    bash(&stage, "sh ./run_tests.sh");
    bash(&stage, "READY=1 sh ./run_tests.sh");
    stage.model.push(Reply::text("All tests pass."));
    say(&terminal, "test it");
    terminal.wait_for("All tests pass.").unwrap();
    let screen = terminal.wait_until("the turn to end", is_idle).unwrap();
    let row = screen.lines().rfind(|row| row.contains("3 passed")).unwrap();
    assert!(row.contains("READY=1 sh ./run_tests.sh") && row.trim_end().ends_with('s'), "{screen}");
    assert!(!screen.contains("Failed") && !screen.contains("exit 1"), "{screen}");
}

/// F-0206: what the person changes with `!` makes a run from before it old, also in the middle of a turn. Then it
/// proves nothing about the files as they are, and a model that says so is asked again.
#[tokio::test(flavor = "multi_thread")]
async fn a_change_of_the_person_makes_an_earlier_run_old() {
    let stage = stage().await;
    write(&stage, "12");
    bash(&stage, "sh ./run_tests.sh");
    let gate = Arc::new(Barrier::new(2));
    stage.model.push(Reply::text(CLAIM).waits_at(&gate));
    stage.model.push(Reply::text("You changed it since, so nobody knows."));
    let terminal = open(&stage, &["--permission-mode", "bypass"], &[]);
    terminal.wait_until("the prompt", is_idle).unwrap();
    say(&terminal, "set the price");
    stage.until_asked(3).await;
    terminal.type_text("!echo 13 > price.txt; exit 4").unwrap();
    terminal.wait_for("echo 13 > price.txt; exit 4").unwrap();
    terminal.press(Key::Enter).unwrap();
    // Once in the command, and once more behind it when it has ended.
    terminal.wait_until("its end", |screen| screen.matches("exit 4").count() == 2).unwrap();
    gate.wait().await;
    terminal.wait_for("so nobody knows.").unwrap();
    let screen = terminal.wait_until("the turn to end", is_idle).unwrap();
    let asked = asked_for_proof(&stage);
    assert!(asked.contains("no command showed that after the last change"), "{asked}");
    let is_proof = |row: &str| row.contains('✓') && row.contains("run_tests.sh");
    assert!(!screen.lines().any(is_proof), "{screen}");
}
