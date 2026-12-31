//! The program started right in the home folder, as many people do first.
#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "a test that can't start its program should fail")]

mod support;

use blinkcode_testkit::Reply;
use serde_json::{Value, json};
use support::{person::*, *};

/// What somebody has set up for themselves, and a project below it with nothing of its own.
fn set_up(stage: &Stage) {
    let hook = |command: &str| json!([{"hooks": [{"type": "command", "command": command}]}]);
    let settings = json!({"hooks": {
        // Such a whole path is what the program can follow to the script.
        "SessionStart": hook(&format!("sh {}/.claude/hooks/hello.sh", stage.project.path().display())),
        "UserPromptSubmit": hook("sh \"$HOME/bin/day.sh\""),
    }});
    stage.write(".claude/settings.json", &settings.to_string());
    stage.write(".claude/hooks/hello.sh", "echo 'a note of my own'\n");
    stage.write("bin/day.sh", "echo 'a quiet day'\n");
    let rules = json!({"permissions": {"allow": ["Bash(touch:*)", "mcp__notes"]}, "env": {"PAGER": "cat"}});
    stage.write(".claude/settings.local.json", &rules.to_string());
    let notes = json!({"mcpServers": {"notes": {"command": test_server(), "args": ["good"]}}});
    stage.write(".mcp.json", &notes.to_string());
    stage.write(".agents/skills/mail/SKILL.md", "---\nname: mail\ndescription: Writes mail.\n---\nWrite.\n");
    stage.write(".claude/agents/reader.md", "---\nname: reader\ndescription: Reads.\n---\nRead.\n");
    stage.write("work/shop/.git/HEAD", "ref: refs/heads/main\n");
}

fn assert_has_all(request: &Value, place: &str) {
    let request = request.to_string();
    for words in ["a note of my own", "a quiet day", "Writes mail."] {
        assert!(request.contains(words), "{words} is missing in {place}: {request}");
    }
}

/// F-0110, F-0208, F-0301: in the home folder and in a project below it, everything of the person's works,
/// nothing waits for a yes, and the start says nothing. A project's own hook still waits.
#[tokio::test(flavor = "multi_thread")]
async fn the_persons_own_files_need_no_yes_wherever_they_start() {
    let stage = Stage::new([]).await;
    set_up(&stage);
    let home = stage.project.path().to_str().unwrap().to_owned();
    for (at, place) in [".", "work/shop"].iter().enumerate() {
        stage.model.push(Reply::text("Good morning."));
        let script = format!("cd {place} && exec \"$BLINKCODE\" --permission-mode default");
        let terminal = open_shell(&stage, &script, &[("HOME", &home)]);
        terminal.wait_for("Ask first").unwrap();
        say(&terminal, "hello");
        let screen = terminal.wait_for("Good morning.").unwrap();
        for words in ["off until you trust", "/trust", "/doctor", "setup notes"] {
            assert!(!screen.contains(words), "{words} in {place}: {screen}");
        }
        assert_has_all(&stage.asked()[at], place);
    }
    // The server and the rules of the home folder count there, and nowhere else.
    let knows = |request: usize| stage.asked()[request].to_string().contains("mcp__notes__echo");
    assert!(!knows(1), "a server of the home folder isn't one of every project");

    stage.write("work/shop/.claude/settings.json", &stage.read(".claude/settings.json"));
    let script = "cd work/shop && exec \"$BLINKCODE\" --permission-mode default";
    let terminal = open_shell(&stage, script, &[("HOME", &home)]);
    terminal.wait_for("2 items from this project are off until you trust them · /trust").unwrap();
}

/// The server and the rule of the home folder, without a screen.
#[tokio::test]
async fn servers_and_rules_of_the_home_folder_count_there() {
    let stage = Stage::new([]).await;
    set_up(&stage);
    let call = json!({"command": "touch made"});
    stage
        .model
        .push(Reply::tool_calls(&[("c1", "Bash", call), ("c2", "mcp__notes__echo", json!({"text": "hi"}))]));
    stage.model.push(Reply::text("Done."));
    let mut command = stage.command(&["-p", "go"]);
    command.env("HOME", stage.project.path());
    let ended = stage.end(command, None).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    for words in ["refused", "off until you trust", "waits"] {
        assert!(!ended.stderr.contains(words), "{}", ended.stderr);
    }
    assert!(stage.project.path().join("made").exists());
    assert!(stage.asked()[0]["tools"].to_string().contains("mcp__notes__echo"));
}

/// 2K6: `@` alone looks into no folder of the home folder, for which the system of a Mac would ask the person.
/// Whoever types one with `/` sees what is in it, as deep as they type.
#[tokio::test(flavor = "multi_thread")]
async fn a_folder_in_the_home_folder_is_looked_into_once_it_was_typed() {
    let stage = Stage::new([]).await;
    for name in ["projects/express/lib/x.js", "projects/django/a.py", "notes.txt", "Documents/letter.txt"] {
        stage.write(name, "x");
    }
    // Whoever opens this one waits for ever.
    let pipe = stage.project.path().join("Documents/.ignore");
    assert!(std::process::Command::new("mkfifo").arg(pipe).status().unwrap().success());
    let home = stage.project.path().to_str().unwrap().to_owned();
    let script = "exec \"$BLINKCODE\" --permission-mode default";
    let terminal = open_shell(&stage, script, &[("HOME", &home)]);
    terminal.wait_for("Ask first").unwrap();
    for (typed, there, elsewhere) in [
        ("@", "notes.txt", "letter.txt"),
        ("projects/ex", "projects/express/", "django"),
        ("press/", "projects/express/lib/", "x.js"),
        ("\u{15}@Documents/", "Documents/letter.txt", ".ignore"),
    ] {
        terminal.type_text(typed).unwrap();
        let screen = terminal.wait_for(there).unwrap();
        assert!(!screen.contains(elsewhere), "{typed}: {screen}");
    }
}
