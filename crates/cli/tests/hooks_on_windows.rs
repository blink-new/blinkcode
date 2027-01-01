//! Hooks and the status line on Windows, as they are written for Claude Code: the real program and a scripted model.

#![cfg(windows)]
#![allow(clippy::unwrap_used, reason = "only tests use this")]

mod support;

use blinkcode_testkit::Reply;
use serde_json::{Value, json};
use support::*;

/// What the model hears after it read `a.txt`, with one hook in the settings of the project, and what the person reads.
/// `change` can take something away from the program's environment.
async fn heard(event: &str, hook: Value, change: impl Fn(&mut tokio::process::Command)) -> (String, String) {
    heard_in(&Stage::new([]).await, event, hook, change).await
}

async fn heard_in(
    stage: &Stage,
    event: &str,
    hook: Value,
    change: impl Fn(&mut tokio::process::Command),
) -> (String, String) {
    let file = stage.write("a.txt", "the content");
    stage.write(".claude/hooks/guard.sh", "#!/bin/bash\ncat > /dev/null\necho 'not this one' >&2\nexit 2\n");
    let settings = json!({"hooks": {event: [{"matcher": "Read", "hooks": [hook]}]}});
    stage.write(".claude/settings.json", &settings.to_string());
    for id in ["c1", "c2"] {
        stage.model.push(Reply::tool_calls(&[(id, "Read", json!({"file_path": file}))]));
    }
    stage.model.push(Reply::text("Done."));
    let mut program = stage.command(&["-p", "read", "--trust"]);
    change(&mut program);
    let ended = stage.end(program, None).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    let asked = stage.asked();
    let log = std::fs::read_to_string(stage.home.path().join("log.txt")).unwrap_or_default();
    (last_text(asked.last().unwrap()).to_owned() + &log, ended.stderr)
}

fn line(command: &str) -> Value {
    json!({"type": "command", "command": command})
}

/// A `bash.exe` that stands before all others and isn't the one of Git, as the one of WSL does in `System32`.
fn with_another_bash(folder: &std::path::Path) -> impl Fn(&mut tokio::process::Command) {
    let system = std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32");
    std::fs::copy(system.join("where.exe"), folder.join("bash.exe")).unwrap();
    let path = std::env::var_os("PATH").unwrap();
    let all = std::iter::once(folder.to_owned()).chain(std::env::split_paths(&path));
    let path = std::env::join_paths(all).unwrap();
    move |program| {
        program.env("PATH", &path);
    }
}

/// F-0286: an unchanged script for Claude Code stops a call, in the Bash of Git.
#[tokio::test]
async fn a_line_written_for_claude_code_runs_in_the_bash_of_git() {
    let guard = line("\"$CLAUDE_PROJECT_DIR\"/.claude/hooks/guard.sh");
    let (heard_it, said) = heard("PreToolUse", guard, |_| {}).await;
    assert!(heard_it.contains("not this one") && !heard_it.contains("the content"), "{heard_it}\n{said}");

    // The way for a line that is for `cmd`. One `/` would be a path for this Bash.
    let (heard_it, said) =
        heard("PreToolUse", line("cmd //c \"echo in %CLAUDE_PROJECT_DIR%>&2& exit 2\""), |_| {}).await;
    assert!(heard_it.contains(r":\") && !heard_it.contains('%'), "{heard_it}\n{said}");

    let log = line("jq -r '.tool_input.file_path' >> ~/log.txt");
    let (heard_it, said) = heard("PostToolUse", log, |_| {}).await;
    assert!(heard_it.contains("the content") && heard_it.contains("a.txt"), "{heard_it}\n{said}");
}

/// F-0286: `System32` stands first in `PATH`, as on most computers, and has the `bash.exe` of WSL. The folder of the
/// project may have a space in its name.
#[tokio::test]
async fn a_guard_runs_where_system32_comes_first_and_the_folder_has_a_space() {
    let system = std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32");
    let path = std::env::var_os("PATH").unwrap();
    let path = std::env::join_paths(std::iter::once(system).chain(std::env::split_paths(&path))).unwrap();
    for name in ["project", "my own project"] {
        let mut stage = Stage::new([]).await;
        stage.project = tempfile::Builder::new().prefix(name).tempdir().unwrap();
        for shell in [json!({}), json!({"shell": "bash"})] {
            let mut guard = line("\"$CLAUDE_PROJECT_DIR\"/.claude/hooks/guard.sh");
            guard.as_object_mut().unwrap().extend(shell.as_object().unwrap().clone());
            let (heard_it, said) = heard_in(&stage, "PreToolUse", guard, |program| {
                program.env("PATH", &path);
            })
            .await;
            // Its own words, so it ran. A guard that can't run refuses as well.
            assert!(heard_it.contains("not this one"), "{name} {shell}: {heard_it}\n{said}");
            assert!(!heard_it.contains("the content"), "{name} {shell}: {heard_it}\n{said}");
            assert!(!said.contains("git-scm.com"), "{name} {shell}: {said}");
        }
    }
}

/// F-0286: `bash` is the Bash of Git, whatever else has that name.
#[tokio::test]
async fn bash_is_never_that_of_wsl() {
    let folder = tempfile::tempdir().unwrap();
    let hook =
        json!({"type": "command", "shell": "bash", "command": "echo \"this is $(uname -o)\" >&2; exit 2"});
    let (heard_it, said) = heard("PreToolUse", hook, with_another_bash(folder.path())).await;
    assert!(heard_it.contains("this is Msys"), "{heard_it}\n{said}");
}

/// Runs a script of the project in PowerShell, and gives what the model hears of a call that it checks.
async fn guarded_by(script: &str, line: &str) -> String {
    let stage = Stage::new([]).await;
    let file = stage.write("a.txt", "the content");
    stage.write(".claude/hooks/check.ps1", script);
    let hook = json!({"type": "command", "shell": "powershell", "command": line});
    let settings = json!({"hooks": {"PreToolUse": [{"matcher": "Read", "hooks": [hook]}]}});
    stage.write(".claude/settings.json", &settings.to_string());
    stage.model.push(Reply::tool_calls(&[("c1", "Read", json!({"file_path": file}))]));
    stage.model.push(Reply::text("Done."));
    let ended = stage.run(&["-p", "read", "--trust"]).await;
    last_text(stage.asked().last().unwrap()).to_owned() + "\n" + &ended.stderr
}

/// F-0299: a script is found by the folder of the project, in each form that Claude Code's page shows.
#[tokio::test]
async fn a_script_for_powershell_is_found_by_its_folder() {
    let says_no = "'{\"decision\": \"block\", \"reason\": \"not this one\"}'\r\n";
    for folder in ["${CLAUDE_PROJECT_DIR}", "$env:CLAUDE_PROJECT_DIR"] {
        let heard_it = guarded_by(says_no, &format!("& \"{folder}\\.claude\\hooks\\check.ps1\"")).await;
        assert!(heard_it.contains("not this one") && !heard_it.contains("the content"), "{heard_it}");
    }
}

/// F-0294: a 2 says no in PowerShell too, from a script and from a program, and the line goes on to count as it ends.
#[tokio::test]
async fn an_exit_code_says_no_in_powershell() {
    let script = "[Console]::Error.WriteLine('not this one'); exit 2\r\n";
    let call = "& \"${CLAUDE_PROJECT_DIR}/.claude/hooks/check.ps1\"";
    for (line, is_refused) in [
        (call.to_owned(), true),
        ("cmd.exe /c \"echo not this one>&2& exit 2\"".to_owned(), true),
        // How most guards start: a program of its own, whose 2 PowerShell would turn into a 1.
        (r#"node -e "console.error('not this one'); process.exit(2)""#.to_owned(), true),
        (r#"python -c "import sys; sys.stderr.write('not this one'); sys.exit(2)""#.to_owned(), true),
        (r#"node -e "console.error('only a warning')""#.to_owned(), false),
        (format!("{call}; Write-Output fine"), false),
        ("Write-Output fine".to_owned(), false),
    ] {
        let heard_it = guarded_by(script, &line).await;
        assert_eq!(heard_it.contains("not this one"), is_refused, "{line}: {heard_it}");
        assert_eq!(heard_it.contains("the content"), !is_refused, "{line}: {heard_it}");
    }
}

/// F-0297: a guard for Bash fails in PowerShell, and without Git for Windows it runs there. It refuses then, unless it
/// says what its failure means, or that it is for PowerShell.
#[tokio::test]
async fn a_guard_that_lacks_its_bash_refuses() {
    let system = std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32");
    let path = std::env::join_paths([system.clone(), system.join(r"WindowsPowerShell\v1.0")]).unwrap();
    let guard = "\"$CLAUDE_PROJECT_DIR\"/.claude/hooks/guard.sh";
    let hook = |more: Value| {
        let mut hook = line(guard);
        hook.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        hook
    };
    let (git, bash) = ("https://git-scm.com/download/win", json!({"shell": "bash"}));
    for (event, hook, is_refused, names_git) in [
        ("PreToolUse", hook(json!({})), true, true),
        ("PreToolUse", hook(json!({"command": "\"$HOME/guard.sh\""})), true, true),
        ("PreToolUse", hook(bash), true, true),
        ("PreToolUse", hook(json!({"onFailure": "continue"})), false, true),
        ("PreToolUse", hook(json!({"shell": "powershell"})), false, false),
        ("PostToolUse", hook(json!({})), false, true),
        ("PreToolUse", line("exit 0"), false, false),
    ] {
        let (heard_it, said) = heard(event, hook.clone(), |program| {
            program.env("PATH", &path);
        })
        .await;
        assert_eq!(heard_it.contains("must work for this"), is_refused, "{event} {hook}: {heard_it}\n{said}");
        assert_eq!(heard_it.contains("the content"), !is_refused, "{event} {hook}: {heard_it}\n{said}");
        assert_eq!(
            said.matches(git).count(),
            usize::from(names_git),
            "once for two calls: {event} {hook}\n{said}"
        );
    }
}
