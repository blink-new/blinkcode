//! The real program, started the way a person starts it.
#![allow(clippy::unwrap_used)]

use std::process::{Command, Output};

use blinkcode_testkit::{Terminal, TerminalOptions};

/// Nothing is inherited, so a test never finds a real home or a real login.
fn blinkcode(arguments: &[&str]) -> Output {
    let home = tempfile::tempdir().unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_blinkcode"));
    command.args(arguments).current_dir(home.path()).env_clear();
    command.env("HOME", home.path()).env("USERPROFILE", home.path());
    let output = command.output().unwrap();
    assert_eq!(std::fs::read_dir(home.path()).unwrap().count(), 0, "it wrote something");
    output
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).unwrap()
}

/// 4P28: whoever comes from Codex hears of both ways back.
#[test]
fn resume_names_the_last_session_too() {
    let output = blinkcode(&["resume"]);
    let said = text(&output.stderr);
    assert!(said.contains("blinkcode --resume") && said.contains("blinkcode --continue"), "{said}");
}

#[test]
fn it_says_its_version() {
    for flag in ["--version", "-V"] {
        let output = blinkcode(&[flag]);
        assert!(output.status.success());
        assert_eq!(
            text(&output.stdout),
            format!("blinkcode {} (early preview)\n", env!("CARGO_PKG_VERSION"))
        );
        assert_eq!(text(&output.stderr), "");
    }
}

#[test]
fn a_wrong_word_is_a_usage_error_and_starts_nothing() {
    let output = blinkcode(&["--versoin"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(text(&output.stderr).contains("--version"), "{}", text(&output.stderr));
    assert_eq!(text(&output.stdout), "");
}

#[test]
fn help_names_the_program() {
    let output = blinkcode(&["--help"]);
    assert!(output.status.success());
    assert!(text(&output.stdout).contains("Usage: blinkcode"), "{}", text(&output.stdout));
    let help = text(&output.stdout).split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(help.contains("Stop this run before it costs more than this, including subagents"), "{help}");
    assert!(help.contains("Stop this run after this many tokens, input and output together"), "{help}");
}

/// 2N11: `-h` is one screen in the usual window, and the terminal breaks no word, however narrow it is.
#[test]
fn the_short_help_is_one_screen_and_breaks_no_word() {
    let home = tempfile::tempdir().unwrap();
    let folder = home.path().display().to_string();
    for (cols, rows) in [(80, 24), (60, 40)] {
        let mut terminal = Terminal::start(TerminalOptions {
            program: env!("CARGO_BIN_EXE_blinkcode").into(),
            args: vec!["-h".into()],
            cwd: home.path().into(),
            env: ["HOME", "USERPROFILE"].map(|name| (name.to_owned(), folder.clone())).into(),
            rows,
            cols,
        })
        .unwrap();
        let screen = terminal.wait_for("blinkcode --help shows all").unwrap();
        assert_eq!(terminal.wait_for_exit().unwrap(), 0);
        let words = screen.split_whitespace().collect::<Vec<_>>().join(" ");
        for all in [
            "An open-source coding agent for your terminal",
            "blinkcode \"fix the failing test\"",
            "--continue Continue the most recent session in this folder",
            "doctor Check your installation, settings, network and sign-in",
        ] {
            assert!(words.contains(all), "{cols}: {all}: {screen}");
        }
    }
}
