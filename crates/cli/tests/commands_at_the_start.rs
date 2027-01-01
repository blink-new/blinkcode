//! A command that is given with the start of the program does what it does when somebody types it, and with `-p` it
//! answers in words or says in one sentence what to do in its place. Nothing of it is sent to a model by mistake.
#![allow(clippy::unwrap_used, reason = "only tests use this")]

mod support;

use blinkcode_testkit::{Key, Reply};
use blinkcode_tui::BUILTINS;
use serde_json::{Value, json};
use support::{person::*, *};

const OTHER: &str = "other/model";

async fn stage() -> Stage {
    let stage = Stage::new([]).await;
    stage.has_models(&[(MODEL, 200_000), (OTHER, 100_000)]);
    let skill = stage.home.path().join(".claude/skills/release/SKILL.md");
    std::fs::create_dir_all(skill.parent().unwrap()).unwrap();
    let text =
        "---\nname: ship-it\ndescription: Publishes a version.\n---\nRaise the number to $ARGUMENTS first.\n";
    std::fs::write(skill, text).unwrap();
    stage
}

/// A session of this folder, to go on with.
async fn with_a_session(stage: &Stage) -> String {
    stage.model.push(Reply::text("It is a shop."));
    let ended = stage.run(&["-p", "What is this?", "--output-format", "json"]).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    ended.result()["session_id"].as_str().unwrap().to_owned()
}

fn started(stage: &Stage, line: &str, more: &[&str]) -> blinkcode_testkit::Terminal {
    open(stage, &[ASKS, more, &[line]].concat(), &[])
}

/// F-0063: every page opens at once, a list opens where a word is missing, and nothing is sent for it.
#[tokio::test(flavor = "multi_thread")]
async fn a_command_at_the_start_opens_what_it_opens_when_it_is_typed() {
    let stage = stage().await;
    for (line, shows) in [
        ("/context", "about "),
        ("/model", "Choose a model"),
        ("/mcp", "Servers"),
        ("/status", "This session"),
        ("/usage", "Usage"),
        ("/config", "Settings"),
        ("/hooks", "Hooks"),
        ("/skills", "Publishes a version."),
        ("/help", "Keys"),
        // With words, in the forms that say what it did.
        ("/model other/model", "other/model"),
        ("/rename the bug", "It is called “the bug” now"),
        ("/copy 7", "There is no answer to copy yet"),
        // What is none says what was meant, and waits.
        ("/contxt", "Did you mean /context?"),
    ] {
        let terminal = started(&stage, line, &[]);
        let screen = terminal.wait_for(shows).unwrap();
        assert!(!screen.contains("esc stop"), "{line}: {screen}");
        drop(terminal);
    }
    assert_eq!(stage.asked().len(), 0, "none of it is for a model");
}

/// F-0063: in a session that goes on it is about what was said there, and a session has to be there before it can be.
#[tokio::test(flavor = "multi_thread")]
async fn a_command_at_the_start_is_about_the_session_that_goes_on() {
    let stage = stage().await;
    let id = with_a_session(&stage).await;
    for (line, more, shows) in [
        ("/rewind", &["--continue"][..], "Go back to before a prompt"),
        ("/rename the bug", &["--resume", &id], "It is called “the bug” now"),
        ("/resume the bug", &[], "It is a shop."),
        ("/resume", &[], "the bug"),
    ] {
        let terminal = started(&stage, line, more);
        terminal.wait_for(shows).unwrap();
        drop(terminal);
    }
    assert_eq!(stage.asked().len(), 1, "only the prompt at the beginning");
}

/// F-0063: a skill takes its words along and begins the work, and a path is no command.
#[tokio::test(flavor = "multi_thread")]
async fn a_skill_or_a_path_at_the_start_is_sent() {
    let stage = stage().await;
    for (line, sends) in [
        ("/release 1.2", "Raise the number to 1.2 first."),
        ("/ship-it 1.3", "Raise the number to 1.3 first."),
        ("/etc/hosts is broken", "/etc/hosts is broken"),
    ] {
        stage.model.push(Reply::text("Good morning."));
        let terminal = started(&stage, line, &[]);
        terminal.wait_for("Good morning.").unwrap();
        drop(terminal);
        let last = stage.asked().last().unwrap().to_string();
        assert!(last.contains(sends), "{line}: {last}");
    }
    assert_eq!(stage.asked().len(), 3);
}

/// F-0063: whoever wants an unknown one to be a message presses Enter. `--plain` reads the same commands.
#[tokio::test(flavor = "multi_thread")]
async fn an_unknown_one_waits_for_enter_and_plain_lines_answer() {
    let stage = stage().await;
    let terminal = started(&stage, "/contxt is no word", &[]);
    terminal.wait_for("enter send as a message").unwrap();
    assert_eq!(stage.asked().len(), 0);
    stage.model.push(Reply::text("Good morning."));
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("Good morning.").unwrap();
    drop(terminal);

    let terminal = started(&stage, "/context", &["--plain"]);
    terminal.wait_for("tokens are in use").unwrap();
    assert_eq!(stage.asked().len(), 1);
}

/// F-0063: with `-p` each command of ours answers or says in one sentence why not, and none of them reaches a model.
#[tokio::test]
async fn every_command_has_an_answer_without_a_screen() {
    let stage = stage().await;
    for builtin in BUILTINS {
        let ended = stage.run(&["-p", &format!("/{}", builtin.name)]).await;
        let (said, why) = (ended.stdout.trim(), ended.stderr.trim());
        match ended.code {
            Some(0) => assert!(!said.is_empty(), "/{} says nothing: {why}", builtin.name),
            Some(2) => {
                assert!(said.is_empty() && why.lines().count() == 1, "/{}: {said}\n{why}", builtin.name);
            }
            code => panic!("/{} ended with {code:?}: {said}\n{why}", builtin.name),
        }
    }
    assert_eq!(stage.asked().len(), 0, "nothing is paid");
}

/// F-0063: what the answers are.
#[tokio::test]
async fn without_a_screen_a_command_answers_in_words() {
    let stage = stage().await;
    let servers = json!({"mcpServers": {"shop": {"command": test_server(), "args": []}}}).to_string();
    for (words, says) in [
        ("/help", "/context: See what uses context"),
        ("/skills", "/release: Publishes a version."),
        ("/mcp", "shop: connected, "),
        ("/mcp shop", "shop: connected, "),
        ("/status", "Model: test/model"),
        ("/agents", "explore: "),
        ("/permissions", "No rules yet."),
        ("/goal", "There is no goal."),
        ("/schedule", "Nothing is scheduled."),
        ("/compact", "There is nothing to summarise yet."),
        ("/config screen.theme", "screen.theme is "),
        // Its other names do the same, and so does a blank before it.
        ("/stats", "0 written"),
        (" /context", "AGENTS.md"),
    ] {
        stage.write("AGENTS.md", "Use tabs.");
        let ended = stage.run(&["-p", words, "--mcp-config", &servers]).await;
        assert_eq!(ended.code, Some(0), "{words}: {}", ended.stderr);
        assert!(ended.stdout.contains(says), "{words}: {}{}", ended.stdout, ended.stderr);
    }
    let ended = stage.run(&["-p", "/skills", "--output-format", "json"]).await;
    assert!(ended.result()["result"].as_str().unwrap().contains("/release"), "{}", ended.stdout);
    assert_eq!(stage.asked().len(), 0, "nothing is paid");
}

/// F-0063: what it can't do is refused with what to do in its place, in JSON too, and before anybody has to sign in.
#[tokio::test]
async fn what_needs_a_screen_says_what_to_do_in_its_place() {
    let stage = stage().await;
    for (words, says) in [
        ("/login", "Run `blinkcode login`"),
        ("/undo", "blinkcode --continue"),
        ("/theme dark", "about the screen"),
        ("/model", "blinkcode models"),
        ("/model other/model", "--model"),
        ("/effort high", "--effort"),
        ("/mode plan", "--permission-mode"),
        ("/permissions plan", "--permission-mode"),
        ("/resume the bug", "Add --resume"),
        ("/mcp nobody", "There is no MCP server nobody here"),
        ("/btw", "/btw why"),
        ("/vim", "ctrl+g"),
        ("/contxt", "Did you mean /context?"),
        ("/xyzzy now", "Unknown command /xyzzy."),
    ] {
        let ended = stage.run(&["-p", words]).await;
        assert_eq!((ended.code, ended.stdout.as_str()), (Some(2), ""), "{words}: {}", ended.stderr);
        assert!(ended.stderr.contains(says), "{words}: {}", ended.stderr);
    }
    let ended = stage.run(&["-p", "/undo", "--output-format", "json"]).await;
    let result = ended.result();
    assert_eq!((&result["is_error"], &result["reason"]), (&json!(true), &json!("usage")), "{result}");
    let mut nobody = stage.command(&["-p", "/login"]);
    nobody.env_remove("BLINK_API_KEY");
    let ended = stage.end(nobody, None).await;
    assert!(ended.stderr.contains("Run `blinkcode login`"), "{}", ended.stderr);
    assert_eq!(stage.asked().len(), 0, "nothing is paid");
}

/// F-0063: words that only begin with a slash go to the model as they are: a path, a comment, and whatever comes through
/// a pipe. A plan is made in plan mode, and a skill has its words.
#[tokio::test]
async fn what_is_meant_for_the_model_still_reaches_it() {
    let stage = stage().await;
    for (words, sends) in [
        ("/etc/hosts is broken", "/etc/hosts is broken"),
        ("/** What is wrong here? */", "/** What is wrong here? */"),
        ("/release 1.2", "Raise the number to 1.2 first."),
        // By the name in its head, too, and in any letters.
        ("/Ship-it 1.3", "Raise the number to 1.3 first."),
        ("/plan move the prices", "move the prices"),
    ] {
        stage.model.push(Reply::text("Fine."));
        let ended = stage.run(&["-p", words]).await;
        assert_eq!(ended.code, Some(0), "{words}: {}", ended.stderr);
        let last = stage.asked().last().unwrap().to_string();
        assert!(last.contains(sends), "{words}: {last}");
        assert_eq!(last.contains("Plan mode is on"), words.starts_with("/plan"), "{words}: {last}");
    }
    stage.model.push(Reply::text("Fine."));
    let ended = stage.run_with_stdin(&["-p"], "/health answered with 500\n").await;
    assert_eq!((ended.code, stage.asked().len()), (Some(0), 6), "{}", ended.stderr);
}

/// F-0063: a session that goes on keeps what was changed in it, and the next run has it.
#[tokio::test]
async fn a_session_that_goes_on_is_changed_from_the_command_line() {
    let stage = stage().await;
    let id = with_a_session(&stage).await;
    let run = |words: &'static str| {
        let (stage, id) = (&stage, &id);
        async move { stage.run(&["-p", words, "--resume", id]).await }
    };
    for (words, says) in [
        ("/model other/model", "This session goes on with other/model."),
        ("/model other/model", "It is so already."),
        ("/rename the bug", "It is called “the bug” now."),
        ("/export talk.md", "Saved to talk.md."),
    ] {
        let ended = run(words).await;
        assert_eq!(ended.code, Some(0), "{words}: {}", ended.stderr);
        assert!(ended.stdout.contains(says), "{words}: {}{}", ended.stdout, ended.stderr);
    }
    let talk = std::fs::read_to_string(stage.project.path().join("talk.md")).unwrap();
    assert!(talk.contains("It is a shop."), "{talk}");
    let mode = run("/mode bypass").await;
    assert!(mode.code == Some(2) && mode.stderr.contains("Add --permission-mode"), "{}", mode.stderr);
    let wrong = run("/model nobody/knows").await;
    assert!(wrong.code != Some(0) && wrong.stderr.contains("nobody/knows"), "{}", wrong.stderr);
    stage.model.push(Reply::text("Yes."));
    assert_eq!(run("Go on").await.code, Some(0));
    assert_eq!(stage.asked().last().unwrap()["model"], Value::from(OTHER));
    assert_eq!(stage.asked().len(), 2);
}

/// F-0063: the words can come from somebody else, such as the title of an issue. Through a pipe they are words, and on the
/// command line they change nothing that decides what is allowed.
#[tokio::test]
async fn words_of_others_change_nothing_that_is_allowed() {
    let stage = stage().await;
    let own = stage.home.path().join("blinkcode");
    let all = || {
        let files = std::fs::read_dir(&own).into_iter().flatten().flatten().map(|entry| entry.path());
        let files = files.filter(|path| path.extension().is_some_and(|end| end == "json"));
        files.map(|path| std::fs::read_to_string(path).unwrap_or_default()).collect::<String>()
    };
    let opens = "/config permissions.defaultMode=bypass";
    for (words, instead) in [
        (opens, "Use /config at the screen."),
        ("/config sandbox.enabled=false", "Use /config at the screen."),
        ("/config hooks={}", "Use /config at the screen."),
        // These would last, and raise somebody's bill.
        ("/config model=other/model", "Use --model for this run"),
        ("/config effort = max", "Use --effort for this run"),
    ] {
        let ended = stage.run(&["-p", words]).await;
        assert_eq!((ended.code, ended.stdout.as_str()), (Some(2), ""), "{words}: {}", ended.stderr);
        assert!(ended.stderr.contains(instead), "{words}: {}", ended.stderr);
    }
    stage.model.push(Reply::text("Fine."));
    let ended = stage.run_with_stdin(&["-p"], opens).await;
    assert_eq!((ended.code, stage.asked().len()), (Some(0), 1), "{}", ended.stderr);
    assert!(stage.asked()[0].to_string().contains(opens), "they are only words");
    assert!(
        !["bypass", "sandbox", "other/model", "max"].iter().any(|word| all().contains(word)),
        "{}",
        all()
    );

    // How things look can be set, also with something in the pipe, which is no part of it.
    let ended = stage.run_with_stdin(&["-p", "/config screen.theme=dark"], "a log").await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    assert!(all().contains("\"dark\""), "{}", all());
    stage.model.push(Reply::text("A disk."));
    let ended = stage.run_with_stdin(&["-p", "/btw what is wrong?"], "disk full").await;
    assert_eq!((ended.code, ended.stdout.trim()), (Some(0), "A disk."), "{}", ended.stderr);
    assert!(stage.asked().last().unwrap().to_string().contains("disk full"));
}

/// F-0063: a session is saved as a new file in the folder of the run and nowhere else.
#[tokio::test]
async fn words_of_others_save_a_session_only_as_a_new_file_here() {
    let stage = stage().await;
    let id = with_a_session(&stage).await;
    let here = stage.project.path();
    let refused = |words: String| {
        let (stage, id) = (&stage, &id);
        async move {
            let ended = stage.run(&["-p", &words, "--resume", id]).await;
            assert_eq!((ended.code, ended.stdout.as_str()), (Some(2), ""), "{words}: {}", ended.stderr);
            ended.stderr
        }
    };

    // Never over a file that is there.
    stage.write("notes.md", "mine");
    assert!(refused("/export notes.md".into()).await.contains("exists already"));
    assert_eq!(std::fs::read_to_string(here.join("notes.md")).unwrap(), "mine");

    // Only inside the folder, whichever way somebody writes another one.
    let outside = tempfile::tempdir().unwrap();
    let absolute = outside.path().join("talk.md");
    for file in ["../talk.md", "docs/../../talk.md", absolute.to_str().unwrap()] {
        let why = refused(format!("/export {file}")).await;
        assert!(why.contains("only in its own folder") && why.contains("blinkcode sessions export"), "{why}");
    }
    assert!(!here.parent().unwrap().join("talk.md").exists());

    // Never through a link, neither as the file nor as a folder on the way.
    #[cfg(unix)]
    {
        let link =
            |to: &std::path::Path, name: &str| std::os::unix::fs::symlink(to, here.join(name)).unwrap();
        link(outside.path(), "docs");
        link(&absolute, "late.md");
        for file in ["docs/talk.md", "late.md"] {
            let why = refused(format!("/export {file}")).await;
            assert!(why.contains("never through a link"), "{file}: {why}");
        }
    }
    assert_eq!(std::fs::read_dir(outside.path()).unwrap().count(), 0, "nothing came there");

    // What a stranger has the agent say must not become what the next one is told.
    for file in ["AGENTS.md", "sub/Claude.md", ".claude/commands/go.md", ".git/hooks/pre-commit"] {
        assert!(refused(format!("/export {file}")).await.contains("what an agent is told"), "{file}");
    }
    assert!(!here.join("AGENTS.md").exists());

    let ended = stage.run(&["-p", "/export talk.md", "--resume", &id]).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    assert!(std::fs::read_to_string(here.join("talk.md")).unwrap().contains("It is a shop."));

    // Without a name the file is called like the session, and a stranger can choose that, too.
    for words in ["/rename CLAUDE", "/export"] {
        let ended = stage.run(&["-p", words, "--resume", &id]).await;
        assert_eq!(ended.code, Some(0), "{words}: {}", ended.stderr);
    }
    assert!(here.join("session-claude.md").exists() && !here.join("claude.md").exists());
}
