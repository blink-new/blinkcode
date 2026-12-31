//! `--debug`, and what it must never write.

#![allow(clippy::unwrap_used, reason = "a test that can't start its program should fail")]

mod support;

use blinkcode_testkit::Reply;
use serde_json::json;
use support::*;

#[tokio::test]
async fn the_log_says_what_happened_and_nothing_private() {
    let read = Reply::tool_calls(&[("c1", "Read", json!({"file_path": "private-name.txt"}))]);
    let stage = Stage::new([read, Reply::text("done")]).await;
    stage.write("private-name.txt", "private content");
    let log = stage.project.path().join("out/what.log");
    let mut command = stage.command(&["-p", "private words", "--debug-file", log.to_str().unwrap()]);
    command.env("SOME_API_KEY", "a-key-of-another-kind");
    let ended = stage.end(command, None).await;
    assert_eq!((ended.code, ended.stdout.as_str()), (Some(0), "done\n"), "{}", ended.stderr);
    let text = std::fs::read_to_string(&log).unwrap();
    for part in ["start ", "model ", "engine "] {
        assert!(text.lines().any(|line| line.contains(part)), "nothing about {part}: {text}");
    }
    assert!(text.contains("tool=\"Read\"") && text.contains("status=200"), "{text}");
    // Where the time of a request goes: reaching the server, sending, and its first answer.
    let mut rest = text.as_str();
    let steps = [
        " asking ",
        " net     connected to ",
        " the request is on its way ",
        " first sign of life ",
        " times ",
    ];
    for step in steps {
        rest = rest.split_once(step).unwrap_or_else(|| panic!("no{step}in its place: {text}")).1;
    }
    // The same in one line, each counted from the beginning of the request.
    let times = rest.lines().next().unwrap();
    let names = ["connected_ms", "sent_ms", "first_byte_ms", "first_word_ms"];
    let times = names.map(|name| {
        let given = times.split_once(&format!(" {name}=")).unwrap_or_else(|| panic!("no {name}: {times}")).1;
        given.split(' ').next().unwrap().parse::<u64>().unwrap()
    });
    assert!(times.is_sorted(), "{times:?}: {text}");
    // At another address than Blink's own nothing goes packed.
    assert!(stage.model.requests().iter().all(|request| request.header("content-encoding").is_none()));
    for hidden in ["private", KEY, "a-key-of-another-kind"] {
        assert!(!text.contains(hidden), "{hidden} is in it: {text}");
    }
}

#[tokio::test]
async fn parts_are_left_out_and_the_file_is_the_owners_alone() {
    let stage = Stage::new([Reply::text("done")]).await;
    let ended = stage.run(&["-p", "go", "--debug=!model"]).await;
    assert_eq!((ended.code, ended.stdout.as_str()), (Some(0), "done\n"), "{}", ended.stderr);
    let logs = stage.home.path().join("blinkcode");
    let file =
        ended.stderr.lines().find_map(|line| line.strip_prefix("What happens is written to ")).unwrap();
    assert!(std::path::Path::new(file).starts_with(&logs), "{file}");
    let text = std::fs::read_to_string(file).unwrap();
    assert!(text.contains("turn finished") && !text.contains("asking"), "{text}");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(file).unwrap().permissions().mode() & 0o777, 0o600);
    }
    let ended = stage.run(&["-p", "go", "--debug=nothing"]).await;
    assert_eq!(ended.code, Some(2));
    assert!(ended.stderr.contains("model"), "it says what there is: {}", ended.stderr);
}
