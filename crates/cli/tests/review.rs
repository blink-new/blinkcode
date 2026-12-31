//! `/review` and `blinkcode review`: somebody who hasn't seen the work looks at a change.
#![allow(clippy::unwrap_used, reason = "only tests use this")]

mod support;

use blinkcode_testkit::Reply;
use serde_json::{Value, json};
use support::{person::*, *};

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
    stage.has_models(&[(MODEL, 200_000), ("test/critic", 200_000)]);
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

/// F-0279: on the screen too, and a skill of the person with this name goes before ours.
#[tokio::test(flavor = "multi_thread")]
async fn a_review_is_asked_for_on_the_screen() {
    for (own, answer) in [(None, FOUND), (Some("Read it twice."), "I read it twice.")] {
        let stage = repository([Reply::text(answer)]).await;
        stage.write("dates.py", BUG);
        if let Some(text) = own {
            let folder = stage.home.path().join(".claude/skills/review");
            std::fs::create_dir_all(&folder).unwrap();
            let skill = format!("---\ndescription: How we review.\n---\n{text}\n");
            std::fs::write(folder.join("SKILL.md"), skill).unwrap();
        }
        let terminal = open(&stage, ASKS, &[]);
        terminal.wait_for("Ask first").unwrap();
        say(&terminal, "/review");
        terminal.wait_for(answer.lines().next().unwrap()).unwrap();
        let asked = last_text(&stage.asked()[0]);
        assert!(asked.contains(own.unwrap_or("+    return b - a")), "{asked}");
    }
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
