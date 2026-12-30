//! What a prompt names with `@`, and what `-f` and `-i` attach.
#![allow(clippy::unwrap_used, reason = "only tests use this")]

mod support;

use blinkcode_testkit::Reply;
use serde_json::json;
use support::*;

/// The smallest PNG there is: one pixel.
const PIXEL: &[u8] = &[
    0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 0x0d, b'I', b'H', b'D', b'R', 0, 0, 0, 1, 0, 0,
    0, 1, 8, 2, 0, 0, 0, 0x90, 0x77, 0x53, 0xde, 0, 0, 0, 0x0c, b'I', b'D', b'A', b'T', 0x08, 0xd7, 0x63,
    0xf8, 0xcf, 0xc0, 0, 0, 0x03, 0x01, 0x01, 0, 0x18, 0xdd, 0x8d, 0xb0, 0, 0, 0, 0, b'I', b'E', b'N', b'D',
    0xae, 0x42, 0x60, 0x82,
];

async fn sent(stage: &Stage, prompt: &str) -> (String, String) {
    let ended = stage.run(&["-p", prompt]).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    (stage.asked().last().unwrap()["messages"].to_string(), ended.stderr)
}

/// F-0585, AGENT-401: a file, some of its lines, and a name with spaces.
#[tokio::test]
async fn named_files_are_in_the_request() {
    let stage = Stage::new((0..3).map(|_| Reply::text("ok"))).await;
    let lines: String = (1..=60).map(|n| format!("content of line {n};\n")).collect();
    stage.write("src/main.rs", &lines);
    stage.write("docs/My Plan.md", "Ship on Monday.");
    let (all, said) = sent(&stage, "Fix @src/main.rs, please").await;
    assert!(all.contains("content of line 1;") && all.contains("content of line 60;"));
    assert!(all.contains("Fix @src/main.rs, please") && said.is_empty(), "{said}");
    let (some, _) = sent(&stage, "Fix @src/main.rs#20-45").await;
    assert!(some.contains("content of line 20;") && some.contains("content of line 45;"));
    assert!(!some.contains("content of line 19;") && !some.contains("content of line 46;"));
    let (spaces, _) = sent(&stage, "Follow @\"docs/My Plan.md\".").await;
    assert!(spaces.contains("Ship on Monday."));
}

/// AGENT-404, AGENT-409, AGENT-410, AGENT-414
#[tokio::test]
async fn what_can_not_be_attached_is_said_and_the_rest_is_left_alone() {
    let stage = Stage::new((0..3).map(|_| Reply::text("ok"))).await;
    for n in 0..230 {
        stage.write(&format!("many/file{n:03}.txt"), "never sent");
    }
    let (folder, _) = sent(&stage, "What is in @many/ ?").await;
    assert!(
        folder.contains("file000.txt") && folder.contains("and 30 more") && !folder.contains("never sent")
    );
    let (_, said) = sent(&stage, "Read @missing.rs and ask me@host.com about @Injectable").await;
    assert!(said.contains("@missing.rs is not attached. There is no such file."), "{said}");
    assert!(!said.contains("Injectable") && !said.contains("host.com"), "{said}");
    #[cfg(unix)]
    {
        let (_, said) = sent(&stage, "Read @/dev/zero").await;
        assert!(said.contains("not a file"), "{said}");
    }
}

/// AGENT-406: a file that was attached counts as read, and only as it was.
#[tokio::test]
async fn an_attached_file_can_be_edited_until_it_changes() {
    let stage = Stage::new([]).await;
    let path = stage.write("a.txt", "one\n");
    let edit = |id: &str, old: &str, new: &str| {
        Reply::tool_calls(&[(id, "Edit", json!({"file_path": path, "old_string": old, "new_string": new}))])
    };
    stage.model.push(edit("c1", "one", "two"));
    stage.model.push(Reply::text("Done."));
    let ended = stage.run(&["-p", "Change @a.txt", "--permission-mode", "bypass"]).await;
    assert_eq!(stage.read("a.txt"), "two\n", "{}", ended.stderr);
}

/// F-0230: a name behind the `@` can be that of an agent.
#[tokio::test]
async fn naming_an_agent_asks_for_it() {
    let stage = Stage::new([Reply::text("ok")]).await;
    let agents = r#"{"critic": {"description": "Finds faults.", "prompt": "You find faults."}}"#;
    stage.run(&["-p", "@critic look at this", "--agents", agents]).await;
    let text = last_text(&stage.asked()[0]);
    assert!(text.contains("The person names the agent critic"), "{text}");
}

/// F-0064: also in the encoding old Windows programs write.
#[tokio::test]
async fn a_file_in_utf_16_is_attached_as_words() {
    let stage = Stage::new([Reply::text("ok")]).await;
    let bytes: Vec<u8> = "\u{feff}Zeile für Zeile\n".encode_utf16().flat_map(u16::to_le_bytes).collect();
    std::fs::write(stage.project.path().join("alt.txt"), bytes).unwrap();
    let ended = stage.run(&["-p", "Read it", "-f", "alt.txt"]).await;
    assert_eq!((ended.code, ended.stderr.as_str()), (Some(0), ""));
    assert!(stage.asked()[0]["messages"].to_string().contains("Zeile für Zeile"));
}

/// F-0064
#[tokio::test]
async fn files_and_pictures_are_attached_with_flags() {
    let stage = Stage::new([Reply::text("ok")]).await;
    stage.write("one.txt", "the first file");
    stage.write("two words.txt", "the second file");
    let picture = stage.project.path().join("dot.png");
    std::fs::write(&picture, PIXEL).unwrap();
    let args = ["-p", "Compare them", "-f", "one.txt", "-f", "two words.txt", "-i", "dot.png"];
    let ended = stage.run(&args).await;
    assert_eq!((ended.code, ended.stderr.as_str()), (Some(0), ""));
    let request = stage.asked().remove(0)["messages"].to_string();
    assert!(request.contains("the first file") && request.contains("the second file"));
    assert!(request.contains("data:image/png;base64,"), "{request}");
    stage.write("notes.md", "# Notes");
    std::fs::write(stage.project.path().join("program"), b"\x7fELF\0\0").unwrap();
    for (option, file, why) in [
        ("-f", "nothing.txt", "There is no file"),
        ("-f", "program", "neither text nor a picture"),
        ("-i", "notes.md", "is no picture"),
    ] {
        let ended = stage.run(&["-p", "go", option, file]).await;
        assert_eq!((ended.code, stage.asked().len()), (Some(2), 1), "{file} is said before it is paid");
        assert!(ended.stderr.contains(why), "{}", ended.stderr);
    }
}
