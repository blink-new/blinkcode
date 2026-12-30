//! Skills, commands and the instructions of folders, from real files through the real program.

#![allow(clippy::unwrap_used, reason = "only tests use this")]

mod support;

use blinkcode_testkit::Reply;
use serde_json::json;
use support::*;

fn home_file(stage: &Stage, name: &str, content: &str) {
    let path = stage.home.path().join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, content).unwrap();
}

const SKILL: &str = "---\nname: release\ndescription: How we publish a version.\n---\nBump $ARGUMENTS first, then tag. More is in ${CLAUDE_SKILL_DIR}/steps.md.\n";

/// F-0127: the text of a skill costs nothing until it is used.
#[tokio::test]
async fn the_model_sees_names_first_and_reads_a_skill_when_it_needs_it() {
    let stage = Stage::new([]).await;
    home_file(&stage, ".claude/skills/release/SKILL.md", SKILL);
    stage.model.push(Reply::tool_calls(&[("c1", "Skill", json!({"skill": "release", "args": "minor"}))]));
    stage.model.push(Reply::text("Done."));
    let ended = stage.run(&["-p", "Publish it"]).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    let asked = stage.asked();
    let first = asked[0].to_string();
    assert!(first.contains("How we publish a version") && !first.contains("then tag"), "{first}");
    let result = last_text(&asked[1]);
    assert!(result.contains("Bump minor first, then tag."), "{result}");
    assert!(result.replace('\\', "/").contains(".claude/skills/release/steps.md"), "{result}");
}

/// F-0559: a skill by its name, and one that isn't there.
#[tokio::test]
async fn a_wrong_name_gives_the_names_there_are() {
    let stage = Stage::new([]).await;
    home_file(&stage, ".claude/skills/release/SKILL.md", SKILL);
    home_file(
        &stage,
        ".claude/skills/review/SKILL.md",
        "---\ndescription: How we review.\n---\nRead it twice.\n",
    );
    home_file(
        &stage,
        ".claude/skills/secret/SKILL.md",
        "---\ndescription: Only for me.\ndisable-model-invocation: true\n---\nHands off.\n",
    );
    for (id, name) in [("c1", "relase"), ("c2", "review")] {
        stage.model.push(Reply::tool_calls(&[(id, "Skill", json!({"skill": name}))]));
    }
    stage.model.push(Reply::text("Done."));
    let ended = stage.run(&["-p", "Publish it"]).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    let asked = stage.asked();
    let (wrong, right) = (last_text(&asked[1]), last_text(&asked[2]));
    assert!(wrong.contains("There is no skill named relase. There are: "), "{wrong}");
    assert!(wrong.contains("release") && wrong.contains("review") && !wrong.contains("secret"), "{wrong}");
    assert!(right.contains("Read it twice."), "{right}");
}

/// F-0125, F-0129: `/name` is a skill, or a file in `commands`.
#[tokio::test]
async fn a_slash_and_a_name_start_a_skill_or_a_command() {
    let stage = Stage::new([Reply::text("a"), Reply::text("b"), Reply::text("c")]).await;
    home_file(&stage, ".claude/skills/release/SKILL.md", SKILL);
    home_file(&stage, ".claude/commands/git/sum.md", "Sum up what $1 changed.");
    stage.run(&["-p", "/release major"]).await;
    stage.run(&["-p", "/git:sum main"]).await;
    stage.run(&["-p", "/etc/hosts is broken"]).await;
    let sent: Vec<String> = stage.asked().iter().map(last_text).collect();
    assert!(sent[0].contains("/release major") && sent[0].contains("Bump major first"), "{}", sent[0]);
    assert!(sent[1].contains("Sum up what main changed."), "{}", sent[1]);
    assert!(sent[2].ends_with("/etc/hosts is broken"), "{}", sent[2]);
}

/// Without a skill the model is not offered the tool for them.
#[tokio::test]
async fn no_skills_cost_nothing() {
    let stage = Stage::new([Reply::text("a")]).await;
    stage.run(&["-p", "hi"]).await;
    let first = stage.asked()[0].to_string();
    assert!(!first.contains("\"Skill\"") && !first.contains("<skills>"), "{first}");
}

/// F-0112
#[tokio::test]
async fn a_folder_speaks_when_work_gets_there() {
    let stage = Stage::new([]).await;
    stage.write("AGENTS.md", "Use tabs.");
    stage.write("CLAUDE.md", "Speak plainly.");
    stage.write("api/AGENTS.md", "Every route needs a test.");
    let one = stage.write("api/one.txt", "1");
    let two = stage.write("api/two.txt", "2");
    let read =
        |id: &str, path: &std::path::Path| Reply::tool_calls(&[(id, "Read", json!({"file_path": path}))]);
    stage.model.push(read("c1", &one));
    stage.model.push(read("c2", &two));
    stage.model.push(Reply::text("Done."));
    stage.run(&["-p", "read both"]).await;
    let asked = stage.asked();
    let first = asked[0].to_string();
    assert!(first.find("Use tabs.").unwrap() < first.find("Speak plainly.").unwrap());
    assert!(!first.contains("Every route"));
    assert!(last_text(&asked[1]).contains("Every route needs a test."));
    assert_eq!(asked[2].to_string().matches("Every route needs a test.").count(), 1, "told once");
    assert_eq!(asked[1]["messages"][0], asked[0]["messages"][0], "the start of the request stays");
}

/// F-0018
#[tokio::test]
async fn it_works_in_the_folder_that_was_named() {
    let stage = Stage::new([]).await;
    let other = tempfile::tempdir().unwrap();
    let path = other.path().canonicalize().unwrap().join("made.txt");
    let write = json!({"file_path": path, "content": "x"});
    stage.model.push(Reply::tool_calls(&[("c1", "Write", write)]));
    stage.model.push(Reply::text("Done."));
    let folder = other.path().to_str().unwrap();
    let ended = stage.run(&["-C", folder, "-p", "go", "--permission-mode", "acceptEdits"]).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    assert!(path.exists(), "{}", ended.stderr);
    assert_eq!(stage.run(&["-C", "/no/such/folder", "-p", "go"]).await.code, Some(2));
}

/// F-0219
#[tokio::test]
async fn compact_makes_room_and_keeps_what_the_person_wants() {
    let stage = Stage::new([Reply::text("It is a shop.")]).await;
    let ended = stage.run(&["-p", "What is this?", "--output-format", "json"]).await;
    let id = ended.result()["session_id"].as_str().unwrap().to_owned();
    stage.model.push(Reply::text("They asked what it is; it is a shop."));
    let ended = stage.run(&["-p", "/compact keep the prices", "--resume", &id]).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    assert!(stage.asked()[1].to_string().contains("keep the prices"));
    stage.model.push(Reply::text("Yes."));
    stage.run(&["-p", "Go on", "--resume", &id]).await;
    let sent = stage.asked()[2].to_string();
    assert!(sent.contains("What is this?") && sent.contains("They asked what it is"), "{sent}");
}

/// A summary keeps the skill, the to-do list and the changed files, and gives the instructions as
/// they are on the disk now.
#[tokio::test]
async fn what_the_work_goes_by_outlives_a_summary() {
    let stage = Stage::new([]).await;
    home_file(&stage, ".claude/skills/release/SKILL.md", SKILL);
    stage.write("AGENTS.md", "Use tabs.");
    let made = stage.project.path().canonicalize().unwrap().join("made.txt");
    let todos = json!({"todos": [{"text": "Write the notes", "status": "in_progress"}]});
    stage.model.push(Reply::tool_calls(&[
        ("c1", "Write", json!({"file_path": made, "content": "x"})),
        ("c2", "TodoWrite", todos),
        ("c3", "Skill", json!({"skill": "release", "args": "minor"})),
    ]));
    stage.model.push(Reply::text("Begun."));
    stage.model.push(Reply::text("The notes stay open until you say more."));
    let args = ["-p", "Publish it", "--permission-mode", "acceptEdits", "--output-format", "json"];
    let ended = stage.run(&args).await;
    let id = ended.result()["session_id"].as_str().unwrap().to_owned();
    stage.write("AGENTS.md", "Use spaces.");
    for summary in ["Half of it is done.", "Most of it is done."] {
        stage.model.push(Reply::text(summary));
        let ended = stage.run(&["-p", "/compact", "--resume", &id]).await;
        assert_eq!(ended.code, Some(0), "{}", ended.stderr);
        stage.model.push(Reply::text("Yes."));
        // The list still has an open item, and the model hears of it once.
        stage.model.push(Reply::text("The notes wait for you."));
        stage.run(&["-p", "Go on", "--resume", &id]).await;
        let sent = stage.asked().last().unwrap()["messages"].to_string();
        for kept in [summary, "Bump minor first, then tag.", "Write the notes", "made.txt", "Use spaces."] {
            assert!(sent.contains(kept), "{kept} is missing in {sent}");
        }
        assert!(!sent.contains("Use tabs."), "{sent}");
        assert_eq!(sent.matches("then tag").count(), 1, "{sent}");
    }
}

/// F-0513: `u` and `/redo` of the screen send these commands.
#[tokio::test]
async fn the_last_prompt_can_be_taken_back_and_brought_back() {
    let stage = Stage::new([]).await;
    let path = stage.write("a.txt", "one\n");
    stage.model.push(Reply::text("Hello."));
    stage.model.push(Reply::tool_calls(&[("c1", "Read", json!({"file_path": path}))]));
    let edit = json!({"file_path": path, "old_string": "one", "new_string": "two"});
    stage.model.push(Reply::tool_calls(&[("c2", "Edit", edit)]));
    stage.model.push(Reply::text("Changed."));
    let say = |text: &str| json!({"type": "user", "message": {"content": text}}).to_string();
    let mut child = stage
        .command(&[
            "-p",
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
            "--permission-mode",
            "bypass",
        ])
        .stdin(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut talk = Talk::with(&mut child);
    talk.say(&say("Hi")).await;
    talk.until("turn_finished").await;
    talk.say(&say("Change it")).await;
    talk.until("turn_finished").await;
    assert_eq!(stage.read("a.txt"), "two\n");

    talk.say(r#"{"type":"plan_rewind"}"#).await;
    let plan = talk.until("rewind_planned").await["plan"].clone();
    assert_eq!((&plan["prompt"], &plan["files"][0]["path"]), (&json!("Change it"), &json!("a.txt")));
    let back = |event: &serde_json::Value| {
        json!({"type": "rewind", "to_event": event, "files": true, "conversation": true}).to_string()
    };
    talk.say(&back(&plan["to_event"])).await;
    let undone = talk.until("rewound").await;
    assert_eq!(stage.read("a.txt"), "one\n");
    stage.model.push(Reply::text("Nothing yet."));
    talk.say(&say("What did you do?")).await;
    talk.until("turn_finished").await;
    let sent = stage.asked().last().unwrap().to_string();
    assert!(sent.contains("Hello.") && !sent.contains("Change it"), "{sent}");

    talk.say(&back(&undone["seq"])).await;
    talk.until("rewound").await;
    assert_eq!(stage.read("a.txt"), "two\n");
    stage.model.push(Reply::text("I changed it."));
    talk.say(&say("And now?")).await;
    talk.until("turn_finished").await;
    let sent = stage.asked().last().unwrap().to_string();
    assert!(sent.contains("Change it") && !sent.contains("What did you do?"), "{sent}");
    talk.finish().await;
    assert_eq!(ended(child).await.code, Some(0));
}

/// F-0110: from the home folder, the root of the project, and each folder down to here.
#[tokio::test]
async fn instructions_are_read_from_the_root_down_to_here() {
    let stage = Stage::new([Reply::text("ok")]).await;
    let made =
        std::process::Command::new("git").args(["init", "-q"]).current_dir(stage.project.path()).status();
    assert!(made.unwrap().success());
    home_file(&stage, ".claude/CLAUDE.md", "I live in Lisbon.");
    stage.write("AGENTS.md", "Root, for agents.");
    stage.write("CLAUDE.md", "Root, for Claude.");
    stage.write("api/AGENTS.md", "The api, for agents.");
    stage.write("api/CLAUDE.md", "The api, for Claude.");
    let folder = stage.project.path().join("api");
    stage.run(&["-C", folder.to_str().unwrap(), "-p", "go"]).await;
    let sent = last_text(&stage.asked()[0]);
    let places: Vec<usize> =
        ["Lisbon", "Root, for agents", "Root, for Claude", "The api, for agents", "The api, for Claude"]
            .iter()
            .map(|words| sent.find(words).unwrap_or_else(|| panic!("no {words:?} in {sent}")))
            .collect();
    assert!(places.is_sorted(), "{places:?}");
}
