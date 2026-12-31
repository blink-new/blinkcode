//! `/review` and `blinkcode review`: somebody who hasn't seen the work looks at a change.
#![allow(clippy::unwrap_used, reason = "only tests use this")]

mod support;

use blinkcode_testkit::{Key, Reply};
use serde_json::{Value, json};
use support::{person::open, *};

const FOUND: &str = "A date in the past gives a negative number.\n\n1. `dates.py:2`: days(3, 1) gives -2. Use abs().\n\nVERDICT: problems";
const FINE: &str = "The change does what it says.\n\nVERDICT: ok";
const BEFORE: &str = "def days(a, b):\n    return 0\n";
const BUG: &str = "def days(a, b):\n    return b - a\n";

/// A repository with one commit on `main`.
async fn repository(replies: impl IntoIterator<Item = Reply>) -> Stage {
    let stage = Stage::new(replies).await;
    stage.write("dates.py", BEFORE);
    git(&stage, &["init", "-q", "-b", "main"]);
    commit(&stage, "first");
    stage
}

fn git(stage: &Stage, arguments: &[&str]) -> String {
    let who = ["-c", "user.name=Test", "-c", "user.email=test@example.com", "-c", "commit.gpgsign=false"];
    let output = std::process::Command::new("git")
        .args(who)
        .args(arguments)
        .current_dir(stage.project.path())
        .env("GIT_CONFIG_GLOBAL", stage.home.path().join("none"))
        .output()
        .unwrap();
    assert!(output.status.success(), "{arguments:?}: {}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

fn commit(stage: &Stage, message: &str) -> String {
    git(stage, &["add", "--all"]);
    git(stage, &["commit", "-q", "-m", message]);
    git(stage, &["rev-parse", "HEAD"])
}

fn tools(request: &Value) -> Vec<String> {
    let tools = request["tools"].as_array().cloned().unwrap_or_default();
    tools.iter().map(|tool| tool["function"]["name"].as_str().unwrap().to_owned()).collect()
}

/// F-0078: what isn't committed, a branch, a commit. Each names the mistake, changes nothing and
/// ends with a number of its own.
#[tokio::test]
async fn a_change_is_reviewed_from_the_shell() {
    let stage = repository((0..3).map(|_| Reply::text(FOUND))).await;
    stage.write("dates.py", BUG);
    stage.write("new.py", "print('new file')\n");
    let check = |ended: &Ended, asked: usize, words: &[&str]| {
        assert_eq!(ended.code, Some(11), "{}", ended.stderr);
        let report = FOUND.strip_suffix("\n\nVERDICT: problems").unwrap();
        assert_eq!(ended.stdout.trim_end(), report);
        let request = &stage.asked()[asked];
        let text = last_text(request);
        for word in words {
            assert!(text.contains(word), "{word}: {text}");
        }
        assert!(
            !tools(request).iter().any(|name| name == "Edit" || name == "Write"),
            "it can't change files"
        );
    };
    let ended = stage.run(&["review", "Look at the borders"]).await;
    let new =
        ["-    return 0\n+    return b - a", "+print('new file')", "The person adds: Look at the borders"];
    check(&ended, 0, &new);
    assert_eq!(stage.read("dates.py"), BUG);

    git(&stage, &["switch", "-q", "-c", "days"]);
    let made = commit(&stage, "count the days between two dates");
    let ended = stage.run(&["review", "--base", "main"]).await;
    check(&ended, 1, &["+    return b - a", "- count the days between two dates"]);
    let ended = stage.run(&["review", "--commit", &made]).await;
    check(&ended, 2, &["+    return b - a", "count the days between two dates"]);
    assert_eq!(git(&stage, &["status", "--porcelain"]), "", "nothing was changed");
}

/// F-0078: a pull request comes from `gh`, which only reads.
#[cfg(unix)]
#[tokio::test]
async fn a_pull_request_is_reviewed_and_nothing_is_posted() {
    use std::os::unix::fs::PermissionsExt;
    let stage = repository([Reply::text(FINE)]).await;
    let folder = stage.home.path().join("bin");
    std::fs::create_dir_all(&folder).unwrap();
    let log = stage.home.path().join("gh.log");
    let script = format!(
        "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\nif [ \"$2\" = view ]; then echo 'Count days'; else \
         printf 'diff --git a/dates.py b/dates.py\\n+    return b - a\\n'; fi\n",
        log.display()
    );
    std::fs::write(folder.join("gh"), script).unwrap();
    std::fs::set_permissions(folder.join("gh"), std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut command = stage.command(&["review", "--pr", "12"]);
    command.env("PATH", format!("{}:{}", folder.display(), std::env::var("PATH").unwrap()));
    let ended = stage.end(command, None).await;
    assert_eq!(
        (ended.code, ended.stdout.as_str()),
        (Some(0), "The change does what it says.\n"),
        "{}",
        ended.stderr
    );
    let text = last_text(&stage.asked()[0]);
    assert!(text.contains("Count days") && text.contains("+    return b - a"), "{text}");
    let calls = std::fs::read_to_string(log).unwrap();
    assert!(calls.lines().all(|line| line.starts_with("pr view 12") || line == "pr diff 12"), "{calls}");
}

/// F-0279, F-0280: in a session the report is the answer, so the next prompt can speak of it. The
/// rules of the project count, and the model is the one for reviews.
#[tokio::test]
async fn a_review_in_a_session_is_an_answer_like_any_other() {
    let stage = repository([Reply::text(FOUND), Reply::text("Repaired.")]).await;
    stage.write("AGENTS.md", "In a review, name every public function without a test.");
    stage.write("dates.py", BUG);
    let settings = json!({"review": {"model": "test/critic"}}).to_string();
    let args = ["-p", "/review", "--output-format", "json", "--settings", &settings];
    let ended = stage.run(&args).await;
    let result = ended.result();
    assert_eq!((ended.code, &result["receipt"]["review"]["passed"]), (Some(0), &json!(false)), "{result}");
    let asked = stage.asked().remove(0);
    assert_eq!(asked["model"], "test/critic");
    assert!(asked["messages"].to_string().contains("name every public function without a test"));
    let id = result["session_id"].as_str().unwrap();
    stage.run(&["-p", "Repair the first one", "--resume", id]).await;
    let next = stage.asked().remove(1);
    let messages = next["messages"].to_string();
    assert!(messages.contains("Use abs()") && !messages.contains("VERDICT"), "{messages}");
    assert_eq!(next["model"], MODEL);
}

/// What can't be reviewed is said, and nothing is paid.
#[tokio::test]
async fn nothing_to_review_costs_nothing() {
    let stage = repository([]).await;
    let plain = Stage::new([]).await;
    for (ended, why) in [
        (stage.run(&["review"]).await, "nothing changed since the last commit"),
        (stage.run(&["review", "--base", "nowhere"]).await, "no branch or commit \"nowhere\""),
        (stage.run(&["review", "--pr", "main"]).await, "is no pull request"),
        (plain.run(&["review"]).await, "not in a Git repository"),
    ] {
        assert_eq!(ended.code, Some(1), "{}", ended.stderr);
        assert!(ended.stderr.contains(why), "{}", ended.stderr);
    }
    assert!(stage.asked().is_empty() && plain.asked().is_empty());
}

/// Prices for the model of these tests, so that a review costs more than a cent.
fn priced() -> String {
    json!({"models": {MODEL: {"price": {"input": 1.0, "output": 5.0}}}}).to_string()
}

/// F-0279: typed at the screen, `/review` lets the person choose, says how much there is and about what
/// it costs, and Enter on the row starts the reviewer. `/diff` still shows the change itself.
#[tokio::test(flavor = "multi_thread")]
async fn the_person_chooses_at_the_screen_what_is_reviewed() {
    let stage = repository([Reply::text(FOUND), Reply::text(FINE)]).await;
    git(&stage, &["switch", "-q", "-c", "days"]);
    stage.write("dates.py", BUG);
    let terminal = open(&stage, &["--settings", &priced()], &[]);
    terminal.wait_for("Model    model").unwrap();
    terminal.type_text("/review").unwrap();
    terminal.wait_for("looks for mistakes in a change").unwrap();
    terminal.press(Key::Enter).unwrap();
    // 6 requests that read 9,000 tokens and more, and 16,000 tokens written.
    let screen = terminal.wait_for("1 file, +1 −1   about $0.").unwrap();
    assert!(screen.contains("What isn't committed") && screen.contains("One commit"), "{screen}");
    assert!(!screen.contains("This branch against"), "it has nothing of its own yet: {screen}");
    assert!(stage.asked().is_empty(), "nothing is sent before the yes");
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("dates.py:2").unwrap();
    let reviewer = &stage.asked()[0];
    assert!(last_text(reviewer).contains("+    return b - a"), "{reviewer}");
    assert!(!tools(reviewer).iter().any(|name| name == "Edit" || name == "Write"));
    assert_eq!(stage.read("dates.py"), BUG, "it changes nothing");
    terminal.wait_until("the turn to end", |screen| !screen.contains("esc to stop")).unwrap();

    terminal.type_text("/diff commit").unwrap();
    terminal.wait_for("› /diff commit").unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("+     return b - a").unwrap();
    terminal.press(Key::Escape).unwrap();
    assert_eq!(stage.asked().len(), 1, "to look at it costs nothing");

    commit(&stage, "count the days between two dates");
    terminal.wait_until("the prompt again", |screen| screen.contains("› Ask for anything")).unwrap();
    terminal.type_text("/review ").unwrap();
    terminal.wait_for("This branch against main").unwrap();
    terminal.press(Key::Up).unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("count the days between two dates").unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("The change does what it says.").unwrap();
    let text = last_text(stage.asked().last().unwrap());
    assert!(
        text.contains("count the days between two dates") && text.contains("+    return b - a"),
        "{text}"
    );
}

/// The plain screen has no list, so it says before the review starts what it is and what it costs.
#[tokio::test(flavor = "multi_thread")]
async fn the_plain_screen_says_the_price_of_a_review_first() {
    let stage = repository([Reply::text(FOUND)]).await;
    stage.write("dates.py", BUG);
    let terminal = open(&stage, &["--plain", "--settings", &priced()], &[]);
    terminal.wait_for("/help lists the commands").unwrap();
    terminal.send(b"/review\r").unwrap();
    let screen = terminal.wait_for("dates.py:2").unwrap();
    let said = "A reviewer looks at this: What isn't committed (1 file, +1 −1, about $0.";
    let (first, found) = (screen.find(said), screen.find("dates.py:2"));
    assert!(first.is_some_and(|first| Some(first) < found), "{screen}");
}
