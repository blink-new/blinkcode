//! Lines without a screen, and where they come from.
#![allow(clippy::unwrap_used, reason = "a test that can't start its program should fail")]

mod support;

use blinkcode_testkit::Reply;
use serde_json::json;
use support::*;

/// Two kinds of pipes.
const PIPES: [&str; 2] = ["long", "late"];

fn pause(seconds: u8) -> String {
    if cfg!(windows) { format!("ping -n {} 127.0.0.1 >nul", seconds + 1) } else { format!("sleep {seconds}") }
}

/// The program behind such a pipe, in a terminal. `line` comes through it last.
fn behind_a_pipe(stage: &Stage, pipe: &str, line: &str, args: &str, more: &[(&str, &str)]) -> (String, u32) {
    let (first, before) = if pipe == "long" { (12_000_000, 0) } else { (1, 4) };
    stage.write("first.txt", &format!("{}\n", " ".repeat(first)));
    stage.write("line.txt", &format!("{line}\n"));
    let show = if cfg!(windows) { "type" } else { "cat" };
    let steps = [pause(before), format!("{show} first.txt"), pause(1), format!("{show} line.txt"), pause(1)];
    let mut terminal = if cfg!(windows) {
        stage.write("run.bat", &format!("@({}) | \"%BLINKCODE%\" {args}\r\n", steps.join(" & ")));
        person::start_shell("cmd.exe", stage, &["/c", "run.bat"], more)
    } else {
        let script = format!("{{ {}; }} | \"$BLINKCODE\" {args}", steps.join("; "));
        person::start_shell("/bin/sh", stage, &["-c", &script], more)
    };
    let code = terminal.wait_for_exit().unwrap();
    (terminal.screen(), code)
}

fn says_what_to_use((screen, code): &(String, u32), case: &str) {
    assert!(screen.contains("blinkcode -p") && *code == 2, "{case}: {code} {screen}");
}

/// They are typed. What comes through a pipe is never one of them, and whoever tries that reads what to use.
#[tokio::test(flavor = "multi_thread")]
async fn plain_lines_need_a_keyboard() {
    let by_setting = r#"{"screen": {"screenReader": true}}"#;
    let dumb = [("TERM", "dumb")];
    let ways = [("--plain", &[][..], "{}"), ("", &dumb, "{}"), ("", &[], by_setting)];
    let mut cases = Vec::new();
    for pipe in PIPES {
        for (option, more, settings) in ways {
            let stage = Stage::new([]).await;
            let folder = stage.home.path().join("blinkcode");
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join("settings.json"), settings).unwrap();
            cases.push((stage, pipe, option, more, settings));
        }
    }
    std::thread::scope(|all| {
        for (stage, pipe, option, more, settings) in &cases {
            all.spawn(move || {
                let args = format!("{option} --permission-mode default");
                let ended = behind_a_pipe(stage, pipe, "!mkdir made", &args, more);
                let case = format!("{pipe} {option} {more:?} {settings}");
                assert!(!stage.project.path().join("made").exists(), "{case}: {}", ended.0);
                says_what_to_use(&ended, &case);
                assert!(stage.asked().is_empty(), "{case}");
            });
        }
    });
}

/// Nor does it answer a question.
#[tokio::test(flavor = "multi_thread")]
async fn a_pipe_answers_no_question() {
    let stages = [Stage::new([]).await, Stage::new([]).await];
    std::thread::scope(|all| {
        for (stage, pipe) in stages.iter().zip(PIPES) {
            all.spawn(move || {
                let path = stage.project.path().join("made.txt");
                let input = json!({"file_path": path, "content": "x"});
                stage.model.push(Reply::tool_calls(&[("w", "Write", input)]));
                stage.model.push(Reply::text("Done."));
                let args = "--plain --permission-mode default \"make it\"";
                let ended = behind_a_pipe(stage, pipe, "yes", args, &[]);
                assert!(!path.exists(), "{pipe}: {}", ended.0);
                says_what_to_use(&ended, pipe);
            });
        }
    });
}
