//! `blinkcode report`: what is in it, and that nothing leaves before a yes.

#![allow(clippy::unwrap_used, reason = "a test that can't start its program should fail")]

mod support;

use blinkcode_testkit::Reply;
use serde_json::json;
use support::*;

/// A session that failed with a key in the message, in a folder below the home.
async fn failed_session() -> (Stage, std::path::PathBuf) {
    let stage = Stage::new([]).await;
    let words = format!("The key {KEY} is not good.");
    stage.model.push(Reply::error(401, json!({"error": {"code": "invalid_api_key", "message": words}})));
    let folder = stage.home.path().join("work/secret-prompt-place");
    std::fs::create_dir_all(&folder).unwrap();
    let mut command = stage.command(&["-p", "my private words"]);
    command.current_dir(&folder);
    assert_eq!(stage.end(command, None).await.code, Some(3));
    (stage, folder)
}

/// F-0081: the file has what helps, and neither a key nor the home folder nor the prompt.
#[tokio::test]
async fn a_saved_report_holds_nothing_private() {
    let (stage, folder) = failed_session().await;
    let before = stage.model.requests().len();
    let file = folder.join("report.txt");
    let run = async || {
        let mut command = stage.command(&["report", "--save", "report.txt"]);
        command.current_dir(&folder);
        stage.end(command, None).await
    };
    let ended = run().await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    let text = std::fs::read_to_string(&file).unwrap();
    for part in ["Version: ", "System: ", "settings", "SignIn: "] {
        assert!(text.contains(part), "{part} is missing: {text}");
    }
    let home = stage.home.path().canonicalize().unwrap();
    for private in [KEY, "my private words", home.to_str().unwrap(), stage.home.path().to_str().unwrap()] {
        assert!(!text.contains(private), "{private} is in it: {text}");
    }
    assert_eq!(stage.model.requests().len(), before, "nobody was asked anything");
    assert_eq!(run().await.code, Some(1), "a file that is there is never written over");
}

/// F-0081: the page opens after a yes, with the same words as on the screen.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn the_page_opens_only_after_a_yes() {
    use blinkcode_testkit::{Key, Terminal, TerminalOptions};
    use std::os::unix::fs::PermissionsExt;
    let (stage, folder) = failed_session().await;
    let browser = stage.home.path().join("browser");
    std::fs::write(&browser, "#!/bin/sh\necho \"$1\" > \"$0.half\"; mv \"$0.half\" \"$0.address\"\n")
        .unwrap();
    std::fs::set_permissions(&browser, std::fs::Permissions::from_mode(0o755)).unwrap();
    let address = browser.with_extension("address");
    for (answer, opens) in [("n", false), ("", false), ("y", true)] {
        let mut env: Vec<(String, String)> = stage
            .command(&[])
            .as_std()
            .get_envs()
            .filter_map(|(name, value)| Some((name.to_str()?.to_owned(), value?.to_str()?.to_owned())))
            .collect();
        env.push(("BROWSER".into(), browser.to_str().unwrap().into()));
        let mut terminal = Terminal::start(TerminalOptions {
            program: env!("CARGO_BIN_EXE_blinkcode").into(),
            args: vec!["report".into()],
            cwd: folder.clone(),
            env,
            rows: 40,
            cols: 200,
        })
        .unwrap();
        let screen = terminal.wait_for("[y/N]").unwrap();
        assert!(screen.contains("SignIn: ") && !address.exists(), "{screen}");
        terminal.type_text(answer).unwrap();
        terminal.press(Key::Enter).unwrap();
        assert_eq!(terminal.wait_for_exit().unwrap(), 0);
        if opens {
            terminal.wait_until("the browser", |_| address.exists()).unwrap();
            let opened = std::fs::read_to_string(&address).unwrap();
            assert!(opened.starts_with("https://github.com/") && opened.contains("SignIn"), "{opened}");
            assert!(!opened.contains(KEY) && !opened.contains("private"), "{opened}");
        } else {
            assert!(terminal.screen().contains("Nothing was sent"));
        }
    }
}
