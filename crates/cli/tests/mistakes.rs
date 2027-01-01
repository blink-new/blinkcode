//! How the program ends when something of ours breaks, here on purpose: with a line for the person, a report that quotes
//! nothing, and the terminal as it was. `BLINKCODE_TEST_BREAKS` names the place, and released programs don't know it.

#![cfg(debug_assertions)]
#![allow(clippy::unwrap_used, reason = "only tests use this")]

mod support;

use blinkcode_testkit::Reply;
use support::*;

const OURS: &str =
    "Blink Code broke off. That is a mistake in Blink Code, not one of yours. The report is in ";
/// What it breaks on, a cut in the middle of the first letter. Rust quotes such a text in its message.
const SECRET: &str = "éclair, the plan nobody may read";

async fn broken(stage: &Stage, place: &str, args: &[&str]) -> Ended {
    let mut command = stage.command(args);
    command.env("BLINKCODE_TEST_BREAKS", place).env("BLINKCODE_TEST_BREAKS_ON", SECRET);
    stage.end(command, None).await
}

fn report(stage: &Stage) -> String {
    std::fs::read_to_string(stage.home.path().join("blinkcode/data/logs/mistakes.log")).unwrap()
}

/// TUI-305: the last words name the command that goes on with this session, and it does. Without a session to come back
/// to there is none. The raw text of the panic stands nowhere, and standard output stays clean.
#[tokio::test]
async fn a_run_that_breaks_says_how_to_go_on() {
    let stage = Stage::new([Reply::text("The first answer.")]).await;
    let ended = broken(&stage, "work", &["-p", "remember the heron", "--output-format", "json"]).await;
    assert_eq!((ended.code, ended.stdout.as_str()), (Some(101), ""), "{}", ended.stderr);
    assert!(ended.stderr.contains(OURS) && !ended.stderr.contains("panicked"), "{}", ended.stderr);
    let command =
        ended.stderr.trim_end().lines().last().unwrap().strip_prefix("To go on: blinkcode ").unwrap();
    stage.model.push(Reply::text("A heron."));
    let args: Vec<_> = command.split(' ').chain(["-p", "what was it?"]).collect();
    let next = stage.run(&args).await;
    assert_eq!((next.code, next.stdout.trim()), (Some(0), "A heron."), "{}", next.stderr);
    assert!(stage.asked().last().unwrap().to_string().contains("remember the heron"));

    stage.model.push(Reply::text("Gone."));
    for (place, args) in [("work", &["-p", "hi", "--no-session-persistence"][..]), ("start", &["-p", "hi"])] {
        let ended = broken(&stage, place, args).await;
        assert_eq!(ended.code, Some(101), "{place}: {}", ended.stderr);
        assert!(
            ended.stderr.contains(OURS) && !ended.stderr.contains("--resume"),
            "{place}: {}",
            ended.stderr
        );
    }
}

/// The report has the place, the version and the system. It quotes nothing of what broke, and nobody else can read it.
#[tokio::test]
async fn the_report_of_a_mistake_quotes_nothing() {
    let stage = Stage::new([Reply::text("The answer.")]).await;
    broken(&stage, "work", &["-p", "remember the heron"]).await;
    // Windows writes the places in our code its own way.
    let report = report(&stage).replace('\\', "/");
    for part in
        ["crates/cli/src/mistakes.rs:", env!("CARGO_PKG_VERSION"), std::env::consts::OS, "char boundary"]
    {
        assert!(report.contains(part), "{part}: {report}");
    }
    for part in ["clair", "nobody may read", "heron", "The answer", KEY] {
        assert!(!report.contains(part), "{part}: {report}");
    }
    #[cfg(unix)]
    {
        let file = stage.home.path().join("blinkcode/data/logs/mistakes.log");
        let mode = std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(file).unwrap().permissions());
        assert_eq!(mode & 0o777, 0o600);
    }
}

/// TUI-305: at a terminal the shell gets its window back, with the line and the command in it. When something breaks
/// while it is given back, the program still ends.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_screen_that_breaks_gives_the_terminal_back() {
    let stage = Stage::new([Reply::text("The first answer.")]).await;
    let script = "\"$BLINKCODE\"; echo \"code=$?\"; stty -a | tr ' ;' '\\n\\n' | grep -x echo && echo it echoes; read line";
    let breaks = |place: &'static str| {
        person::open_shell(
            &stage,
            script,
            &[("BLINKCODE_TEST_BREAKS", place), ("BLINKCODE_TEST_BREAKS_ON", SECRET)],
        )
    };
    let terminal = breaks("work");
    terminal.wait_until("an empty prompt", blinkcode_testkit::look::is_idle).unwrap();
    person::say(&terminal, "remember the heron");
    terminal.wait_for("it echoes").unwrap();
    let screen = terminal.screen();
    person::wait_for_words(&terminal, OURS);
    assert!(screen.contains("To go on: blinkcode --resume ") && screen.contains("code=101"), "{screen}");
    assert!(!screen.contains("panicked") && !screen.contains("Ask a follow-up"), "{screen}");
    assert!(report(&stage).contains("window 100x40"), "{}", report(&stage));

    stage.model.push(Reply::text("The second answer."));
    let terminal = breaks("work,giving-back");
    terminal.wait_until("an empty prompt", blinkcode_testkit::look::is_idle).unwrap();
    person::say(&terminal, "once more");
    terminal.wait_for("code=134").unwrap();
}
