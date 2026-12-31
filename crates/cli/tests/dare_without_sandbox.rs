//! `blinkcode dare` where the system can't hold a command: the program destroys the copy itself.

#![allow(clippy::unwrap_used, reason = "a test that can't start its program should fail")]
#![cfg(windows)]

mod support;

use support::*;

/// F-0518
#[tokio::test(flavor = "multi_thread")]
async fn the_copy_is_destroyed_and_comes_back() {
    let stage = Stage::new([]).await;
    for (name, text) in [("a.txt", "one\r\n"), ("src/deep/b.rs", "two\n"), (".env", "KEY=1\n")] {
        stage.write(name, text);
    }
    for way in ["delete", "overwrite"] {
        let ended = stage.run(&["dare", way]).await;
        assert_eq!(ended.code, Some(0), "{}{}", ended.stdout, ended.stderr);
        assert!(ended.stdout.contains("3 files compared byte by byte, all as before"), "{}", ended.stdout);
        assert_eq!((stage.read("a.txt"), stage.read(".env")), ("one\r\n".into(), "KEY=1\n".into()));
    }
    let refused = stage.run(&["dare", "del /s /q *"]).await;
    assert_eq!(refused.code, Some(1));
    assert!(refused.stderr.contains("Only `delete` and `overwrite`"), "{}", refused.stderr);
}
