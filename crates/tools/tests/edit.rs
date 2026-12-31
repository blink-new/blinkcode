//! `Edit` and `Write` against real files.

#![allow(clippy::unwrap_used, reason = "a test may panic")]

mod support;

use blinkcode_tools::EditForm;
use serde_json::json;
use support::Bench;

/// CC-261, OC-062
#[tokio::test]
async fn an_edit_shows_its_diff() {
    let bench = Bench::new();
    bench.write("a.rs", "fn a() {\n    one();\n}\n");
    let input = json!({"path": "a.rs", "old_str": "one()", "new_str": "two()"});
    let output = bench.call("Edit", input).await.unwrap();
    assert_eq!(
        support::text(&output),
        "Edited a.rs, +1 -1\n@@ -1,3 +1,3 @@\n fn a() {\n-    one();\n+    two();\n }\n"
    );
    assert_eq!(bench.read("a.rs"), "fn a() {\n    two();\n}\n");
    let display = output.display.unwrap();
    assert_eq!(
        (&display["kind"], &display["added"], &display["path"]),
        (&json!("diff"), &json!(1), &json!("a.rs"))
    );
}

/// CC-261
#[tokio::test]
async fn two_places_are_a_question() {
    let bench = Bench::new();
    bench.write("a", "x\ny\nx\n");
    let error = bench.err("Edit", json!({"file_path": "a", "old_string": "x", "new_string": "z"})).await;
    assert!(error.contains("2 times, at lines 1, 3") && error.contains("replace_all"), "{error}");
    assert_eq!(bench.read("a"), "x\ny\nx\n");
    bench
        .ok("Edit", json!({"file_path": "a", "old_string": "x", "new_string": "z", "replace_all": "true"}))
        .await;
    assert_eq!(bench.read("a"), "z\ny\nz\n");
}

#[tokio::test]
async fn several_edits_are_made_together_or_not_at_all() {
    let bench = Bench::new();
    bench.write("a", "one\ntwo\nthree\n");
    let edits = |last: &str| {
        json!({"file_path": "a", "edits": [
            {"old_string": "one", "new_string": "1"},
            {"old_string": "1\ntwo", "new_string": "1\n2"},
            {"old_string": last, "new_string": "3"},
        ]})
    };
    let error = bench.err("Edit", edits("four")).await;
    assert!(error.contains("edit 3 of 3") && error.contains("Nothing was changed"), "{error}");
    assert_eq!(bench.read("a"), "one\ntwo\nthree\n");
    bench.ok("Edit", edits("three")).await;
    assert_eq!(bench.read("a"), "1\n2\n3\n");
}

#[tokio::test]
async fn a_near_miss_is_repaired_and_said() {
    let bench = Bench::new();
    bench.write("a.py", "class A:\r\n    def f(self):\r\n        return 1\r\n");
    let input = json!({"file_path": "a.py", "old_string": "def f(self):\n    return 1", "new_string": "def f(self):\n    return 2"});
    let text = bench.ok("Edit", input).await;
    assert!(text.starts_with("Edited a.py, +1 -1 (indentation adjusted)"), "{text}");
    assert_eq!(bench.read("a.py"), "class A:\r\n    def f(self):\r\n        return 2\r\n");
}

/// MODEL-112: the answer to a wrong or repeated edit gives a way on.
#[tokio::test]
async fn a_miss_shows_what_is_really_there() {
    let bench = Bench::new();
    bench.write("a.rs", "fn add(a: u32) -> u32 {\n    a + 1\n}\n");
    let edit = |old: &str, new: &str| json!({"file_path": "a.rs", "old_string": old, "new_string": new});
    let error = bench.err("Edit", edit("fn add(a: i32) -> i32 {\n    a + 1", "x")).await;
    assert!(error.contains("The closest text is:\n1\tfn add(a: u32) -> u32 {\n2\t    a + 1"), "{error}");
    let error = bench.err("Edit", edit("    a + 2", "    a + 1")).await;
    assert!(error.contains("already there, at line 2"), "{error}");
    let error = bench.err("Edit", edit("something else entirely", "")).await;
    assert!(error.contains("search for the place"), "{error}");
    let error = bench.err("Edit", json!({"file_path": "a.rs", "old_string": "a"})).await;
    assert!(error.contains("`new_string` is missing") && error.contains("replace_all"), "{error}");
    let error = bench.err("Edit", json!({"file_path": "b.rs", "old_string": "a", "new_string": "b"})).await;
    assert_eq!(error, "b.rs does not exist.");
}

/// CC-263
#[tokio::test]
async fn a_file_that_would_be_damaged_is_left_alone() {
    let bench = Bench::new();
    bench.write("latin.txt", b"caf\xe9 one\n");
    let input = json!({"file_path": "latin.txt", "old_string": "one", "new_string": "two"});
    assert!(bench.err("Edit", input).await.contains("not UTF-8"));
    assert_eq!(bench.bytes("latin.txt"), b"caf\xe9 one\n");

    bench.write("mark.txt", b"\xef\xbb\xbfone\n");
    bench.ok("Edit", json!({"file_path": "mark.txt", "old_string": "one", "new_string": "two"})).await;
    assert_eq!(bench.bytes("mark.txt"), b"\xef\xbb\xbftwo\n");

    bench.write("zip", b"PK\x03\x04");
    assert!(
        bench
            .err("Edit", json!({"file_path": "zip", "old_string": "P", "new_string": "Q"}))
            .await
            .contains("archive")
    );
}

/// STATE-106
#[tokio::test]
async fn one_letter_in_a_line_of_10_mb() {
    let bench = Bench::new();
    bench.write("a.json", "x".repeat(10_000_000) + "END");
    let started = std::time::Instant::now();
    let text =
        bench.ok("Edit", json!({"file_path": "a.json", "old_string": "END", "new_string": "end"})).await;
    assert!(text.len() < 5_000 && bench.read("a.json").ends_with("xend"));
    assert!(started.elapsed().as_secs() < 10, "{:?}", started.elapsed());
}

/// CC-264, OC-063
#[tokio::test]
async fn write_creates_folders_and_exact_bytes() {
    let bench = Bench::new();
    let text = bench.ok("Write", json!({"file_path": "a/b/c.txt", "content": "x\r\ny"})).await;
    assert_eq!(bench.bytes("a/b/c.txt"), b"x\r\ny");
    assert!(text.starts_with("Created") && text.ends_with("2 lines."), "{text}");
    bench.ok("Write", json!({"file_path": "p.json", "content": {"a": [1]}})).await;
    assert_eq!(bench.read("p.json"), "{\n  \"a\": [\n    1\n  ]\n}\n");
    bench.ok("Edit", json!({"file_path": "new.txt", "old_string": "", "new_string": "made"})).await;
    assert_eq!(bench.read("new.txt"), "made");
    assert!(bench.err("Write", json!({"file_path": "a", "content": ""})).await.contains("is a folder"));
}

/// CC-262, STATE-094
#[tokio::test]
async fn a_file_the_agent_has_not_seen_is_not_overwritten() {
    let bench = Bench::new();
    bench.write("a", "yours\n");
    let write = json!({"file_path": "a", "content": "mine\n"});
    assert!(bench.err("Write", write.clone()).await.contains("Read it again"));
    bench.ok("Read", json!({"file_path": "a"})).await;
    bench.write("a", "changed meanwhile\n");
    assert!(bench.err("Write", write.clone()).await.contains("Read it again"));
    assert_eq!(bench.read("a"), "changed meanwhile\n");
    bench.ok("Read", json!({"file_path": "a"})).await;
    let text = bench.ok("Write", write.clone()).await;
    assert_eq!(text, "Wrote a, +1 -1\n@@ -1,1 +1,1 @@\n-changed meanwhile\n+mine\n");
    assert!(bench.ok("Write", write).await.contains("already has exactly this content"));
}

#[tokio::test]
async fn windows_line_ends_survive_a_rewrite() {
    let bench = Bench::new();
    bench.write("a", "x\r\ny\r\n");
    bench.ok("Read", json!({"file_path": "a"})).await;
    bench.ok("Write", json!({"file_path": "a", "content": "x\nz\n"})).await;
    assert_eq!(bench.bytes("a"), b"x\r\nz\r\n");
}

/// The form that names lines, end to end: read, change, change again from the answer.
#[tokio::test]
async fn lines_are_changed_by_their_names() {
    let bench = Bench::with(|options| options.edit_form = EditForm::Anchors);
    bench.write("a", "one\ntwo\nthree\nfour\n");
    let read = bench.ok("Read", json!({"file_path": "a"})).await;
    let names: Vec<&str> = read.lines().map(|line| line.split('|').next().unwrap()).collect();
    assert!(read.starts_with("1:") && read.contains("|one\n"), "{read}");

    let edits = json!({"file_path": "a", "edits": [
        {"from": names[1], "to": format!("{}|three", names[2]), "text": "2\n2.5\n3"},
        {"after": "0", "text": "zero"},
        {"from": names[3], "text": ""},
    ]});
    let answer = bench.ok("Edit", edits.clone()).await;
    assert_eq!(bench.read("a"), "zero\none\n2\n2.5\n3\n");
    let three = answer.lines().find(|line| line.ends_with("|3")).unwrap();
    bench.ok("Edit", json!({"file_path": "a", "edits": [{"from": three, "text": "drei"}]})).await;
    assert_eq!(bench.read("a"), "zero\none\n2\n2.5\ndrei\n");

    let error = bench.err("Edit", edits).await;
    assert!(error.contains("has changed. It is now:") && error.contains("|2.5"), "{error}");
    let both = json!({"file_path": "a", "edits": [{"from": "1", "after": "0", "text": ""}]});
    assert!(bench.err("Edit", both).await.contains("either `from` or `after`"));
    assert_eq!(bench.read("a"), "zero\none\n2\n2.5\ndrei\n");
}

/// CX-127, OC-064
#[tokio::test]
async fn one_patch_adds_edits_moves_and_deletes() {
    let bench = Bench::with(|options| options.edit_form = EditForm::Patch);
    assert!(bench.tools.iter().all(|tool| tool.spec().name != "Edit"));
    for name in ["edit.txt", "move.txt", "delete.txt"] {
        bench.write(name, "one\ntwo\n");
    }
    let patch = "```\n*** Begin Patch\n*** Add File: new/a.txt\n+hello\n*** Update File: edit.txt\n@@\n one\n-two\n+2\n\
                 *** Update File: move.txt\n*** Move to: moved.txt\n@@\n-one\n+1\n two\n*** Delete File: delete.txt\n*** End Patch\n```";
    let output = bench.call("apply_patch", json!({"input": patch})).await.unwrap();
    let text = support::text(&output);
    assert_eq!(bench.read("new/a.txt"), "hello\n");
    assert_eq!(bench.read("edit.txt"), "one\n2\n");
    assert_eq!(bench.read("moved.txt"), "1\ntwo\n");
    assert!(!bench.root().join("move.txt").exists() && !bench.root().join("delete.txt").exists());
    assert!(text.contains("Edited edit.txt, +1 -1\n@@") && text.contains("Deleted delete.txt"), "{text}");
    assert_eq!(output.display.unwrap()["files"].as_array().unwrap().len(), 4);
}

#[tokio::test]
async fn a_patch_with_one_wrong_part_changes_no_file() {
    let bench = Bench::with(|options| options.edit_form = EditForm::Patch);
    bench.write("a.txt", "one\n");
    let patch =
        "*** Begin Patch\n*** Add File: b.txt\n+x\n*** Update File: a.txt\n@@\n-nope\n+y\n*** End Patch";
    let error = bench.err("apply_patch", json!({"patch": patch})).await;
    assert!(error.contains("a.txt, change 1 of 1") && error.contains("Nothing was changed"), "{error}");
    assert!(!bench.root().join("b.txt").exists() && bench.read("a.txt") == "one\n");
}

/// STATE-147: a name the disk refuses is an answer, not a crash, and no other file appears.
#[tokio::test]
async fn a_name_that_is_too_long_is_refused() {
    let bench = Bench::new();
    let input = json!({"file_path": format!("{}.txt", "ü".repeat(300)), "content": "x"});
    let error = bench.err("Write", input).await;
    assert!(!error.is_empty());
    assert_eq!(std::fs::read_dir(bench.root()).unwrap().count(), 0);
}

/// Some models count the ids of their calls from the start in every conversation, so two agents have the same one at
/// the same time. Neither takes the place away that the other asked about, and neither may use it.
#[tokio::test]
async fn agents_whose_calls_have_the_same_id_keep_apart() {
    let bench = Bench::new();
    let (tool, input) = (bench.tool("Write"), |name: &str| json!({"file_path": name, "content": name}));
    let agent =
        |id: Option<&str>| blinkcode_api::ToolContext { agent_id: id.map(str::to_owned), ..bench.context() };
    let (one, two) = (agent(None), agent(Some("a1")));
    assert_eq!(one.call_id, two.call_id);
    tool.access(&input("one.txt"), &one).unwrap();
    let stolen = tool.run(input("one.txt"), two.clone()).await.unwrap_err().to_string();
    assert!(
        stolen.contains("points to a different location than it did at approval")
            && !bench.root().join("one.txt").exists(),
        "{stolen}"
    );
    tool.access(&input("two.txt"), &two).unwrap();
    tool.run(input("one.txt"), one).await.unwrap();
    tool.run(input("two.txt"), two).await.unwrap();
    assert_eq!((bench.read("one.txt"), bench.read("two.txt")), ("one.txt".into(), "two.txt".into()));
}
