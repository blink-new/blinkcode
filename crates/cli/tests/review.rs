//! `/review` and `blinkcode review`: somebody who hasn't seen the work looks at a change.
#![allow(clippy::unwrap_used, reason = "only tests use this")]

mod support;

use blinkcode_testkit::{Key, Reply};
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
         printf 'diff --git a/dates.py b/dates.py\\n--- a/dates.py\\n+++ b/dates.py\\n@@ -2 +2 @@\\n-    return 0\\n+    return b - a\\n'; fi\n",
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
        if own.is_none() {
            // Ours asks what it is about, and says how much that is.
            let screen = terminal.wait_for("1 file, +1 −1").unwrap();
            assert!(screen.contains("What isn't committed") && screen.contains("One commit"), "{screen}");
            assert!(!screen.contains("This branch against") && !screen.contains('$'), "{screen}");
            assert!(stage.asked().is_empty(), "nothing is sent before the yes");
            terminal.press(Key::Enter).unwrap();
        }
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
        (stage.run(&["review"]).await, "No changes since the last commit"),
        (stage.run(&["review", "--base", "nowhere"]).await, "no branch or commit \"nowhere\""),
        (stage.run(&["review", "--pr", "main"]).await, "is no pull request"),
        (plain.run(&["review"]).await, "isn't in a Git repository"),
    ] {
        assert_eq!(ended.code, Some(1), "{}", ended.stderr);
        assert!(ended.stderr.contains(why), "{}", ended.stderr);
    }
    assert!(stage.asked().is_empty() && plain.asked().is_empty());
}

/// F-0279: a branch against the one it began from, and one commit from a list of them. Words need no choice.
#[tokio::test(flavor = "multi_thread")]
async fn what_is_reviewed_is_chosen_from_a_list() {
    let stage = repository([Reply::text(FOUND), Reply::text(FINE), Reply::text(FINE)]).await;
    git(&stage, &["switch", "-q", "-c", "days"]);
    stage.write("dates.py", BUG);
    commit(&stage, "count the days between two dates");
    let terminal = open(&stage, ASKS, &[]);
    terminal.wait_for("Ask first").unwrap();
    let ends = || terminal.wait_until("the turn to end", |screen| !screen.contains("esc to stop")).unwrap();
    let sent = || last_text(stage.asked().last().unwrap());

    terminal.type_text("/review ").unwrap();
    terminal.wait_for("This branch against main").unwrap();
    terminal.press(Key::Down).unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("dates.py:2").unwrap();
    ends();
    assert!(sent().contains("- count the days between two dates"), "{}", sent());

    terminal.type_text("/review ").unwrap();
    terminal.wait_for("One commit").unwrap();
    terminal.press(Key::Up).unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("just now").unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("The change does what it says.").unwrap();
    ends();
    assert!(sent().contains("+    return b - a"), "{}", sent());

    stage.write("dates.py", BEFORE);
    say(&terminal, "/review is it right for leap years?");
    terminal.wait_until("the answer", |_| stage.asked().len() == 3).unwrap();
    assert!(sent().contains("The person adds: is it right for leap years?"), "{}", sent());
    ends();
}

/// AGENT-184: a review that nobody carried out never looks like one that found nothing.
#[tokio::test]
async fn a_review_that_failed_is_no_clean_review() {
    let no_money = Reply::error(402, json!({"error": {"message": "Your credits are used up"}}));
    let cut_off = Reply::text("I looked at the first line and it");
    let stage = repository([no_money, cut_off]).await;
    stage.write("dates.py", BUG);
    let ended = stage.run(&["review"]).await;
    assert!(!matches!(ended.code, Some(0 | 11)), "{:?}: {}", ended.code, ended.stdout);
    assert!(ended.stdout.is_empty() && ended.stderr.contains("credits are used up"), "{}", ended.stderr);
    // One that ends without a verdict counts as one that has something to say.
    let ended = stage.run(&["review"]).await;
    assert_eq!(ended.code, Some(11), "{} {}", ended.stdout, ended.stderr);
}

/// What a rule keeps from being read isn't read in a change either. The reviewer and the person hear which files that
/// are.
#[tokio::test]
async fn a_review_shows_nothing_that_a_rule_hides() {
    let rules = r#"{"permissions": {"deny": ["Read(./secrets/**)"]}}"#;
    let args = ["review", "--settings", rules];
    let stage = repository([Reply::text(FINE)]).await;
    stage.write("secrets/a.txt", "HIDDEN-TEXT-OLD\n");
    commit(&stage, "second");
    stage.write("secrets/a.txt", "HIDDEN-TEXT-NEW\n");
    stage.write("secrets/new.txt", "HIDDEN-TEXT-NEW\n");
    let ended = stage.run(&args).await;
    assert_eq!((ended.code, stage.asked().len()), (Some(1), 0), "{}", ended.stderr);
    assert!(ended.stderr.contains("a rule hides them: secrets/a.txt, secrets/new.txt"), "{}", ended.stderr);
    stage.write("dates.py", BUG);
    let ended = stage.run(&args).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    let asked = stage.asked()[0].to_string();
    assert!(asked.contains("return b - a") && !asked.contains("HIDDEN-TEXT-"), "{asked}");
    for words in [&asked, &ended.stderr] {
        assert!(words.contains("a rule hides them: secrets/a.txt, secrets/new.txt"), "{words}");
    }
}

/// The same for a merge, where Git has a form of its own, and in the middle of a conflict.
#[tokio::test]
async fn a_merge_is_reviewed_without_what_a_rule_hides() {
    let args = ["review", "--settings", r#"{"permissions": {"deny": ["Read(./secrets/**)"]}}"#];
    let stage = repository([Reply::text(FINE), Reply::text(FINE)]).await;
    let both = |secret: &str, days: &str| {
        stage.write("secrets/a.txt", &format!("first\n{secret}\n"));
        stage.write("dates.py", days);
    };
    both("HIDDEN-TEXT-BASE", BEFORE);
    commit(&stage, "second");
    git(&stage, &["checkout", "-q", "-b", "side"]);
    both("HIDDEN-TEXT-SIDE", BUG);
    commit(&stage, "side");
    git(&stage, &["checkout", "-q", "main"]);
    both("HIDDEN-TEXT-MAIN", "def days(a, b):\n    return 1\n");
    commit(&stage, "main");
    // It ends with a conflict in both files.
    let who = ["-c", "user.name=Test", "-c", "user.email=test@example.com"];
    let mut merge = std::process::Command::new("git");
    merge.args(who).args(["merge", "side"]).current_dir(stage.project.path());
    assert!(!merge.env("GIT_CONFIG_GLOBAL", "/dev/null").output().unwrap().status.success());
    let looked = async |more: &[&str], words: &str| {
        let ended = stage.run(&[&args[..], more].concat()).await;
        assert_eq!(ended.code, Some(0), "{}", ended.stderr);
        let asked = stage.asked().pop().unwrap().to_string();
        assert!(asked.contains(words) && !asked.contains("HIDDEN-TEXT-"), "{asked}");
        for said in [&asked, &ended.stderr] {
            assert!(said.contains("because a rule hides them: secrets/a.txt"), "{said}");
        }
    };
    looked(&[], "<<<<<<< HEAD").await;
    both("HIDDEN-TEXT-BOTH", "def days(a, b):\n    return abs(b - a)\n");
    let merged = commit(&stage, "merged");
    looked(&["--commit", &merged], "return abs(b - a)").await;
}
