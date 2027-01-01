//! Skills, commands and the instructions of folders, from real files through the real program.

#![allow(clippy::unwrap_used, reason = "only tests use this")]

mod support;

use blinkcode_testkit::{Key, Reply};
use serde_json::json;
use support::{person::*, *};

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

/// 4P24: a model that looks for a skill and hears that there is none has not failed at anything. The person sees one
/// quiet row, and the proposals are for the model.
#[tokio::test(flavor = "multi_thread")]
async fn a_skill_that_is_not_there_is_no_failure() {
    let stage = Stage::new([
        Reply::tool_calls(&[("c1", "Skill", json!({"skill": "relase"}))]),
        Reply::text("Then without it."),
    ])
    .await;
    home_file(&stage, ".claude/skills/release/SKILL.md", SKILL);
    let terminal = open(&stage, ASKS, &[]);
    say(&terminal, "Publish it");
    let screen = terminal.wait_for("Then without it.").unwrap();
    let row = screen.lines().find(|row| row.contains("relase")).unwrap_or_default();
    assert!(row.contains("not found"), "{screen}");
    assert!(!screen.contains("failed") && !screen.contains("There are:"), "{screen}");
    assert!(
        last_text(&stage.asked()[1]).contains("There are: blinkcode, release"),
        "the model hears what there is"
    );
    assert_eq!(leave(terminal), 0);
}

/// F-0127: with hundreds of skills the list stays short, whatever the model can read at once. All names
/// are in it, words find the right one, and what was used is described from then on.
#[tokio::test]
async fn hundreds_of_skills_stay_a_short_list() {
    let stage = Stage::new([]).await;
    let filler = "It has steps, examples and hints for everything that can go wrong on the way. ".repeat(5);
    for number in 0..250 {
        let text = format!("---\ndescription: Subject {number}. {filler}\n---\nText {number}.\n");
        home_file(&stage, &format!(".claude/skills/some-skill-{number}/SKILL.md"), &text);
    }
    let bank =
        "---\ndescription: Use when a bank takes a payment back. Collects evidence.\n---\nAsk the bank.\n";
    home_file(&stage, ".claude/skills/dispute/SKILL.md", bank);
    for (id, wanted) in [("c1", "evidence for the bank"), ("c2", "dispute")] {
        stage.model.push(Reply::tool_calls(&[(id, "Skill", json!({"skill": wanted}))]));
    }
    for text in ["Done.", "Again."] {
        stage.model.push(Reply::text(text));
    }
    let ended = stage.run(&["-p", "The bank took a payment back"]).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    let quiet = stage.run(&["-p", "go on", "--no-session-persistence"]).await;
    assert_eq!(quiet.code, Some(0), "{}", quiet.stderr);

    let asked = stage.asked();
    let list = |request: &serde_json::Value| {
        let text = request["messages"].to_string();
        let from = text.find("<skills>").unwrap();
        text[from..text.find("</skills>").unwrap()].to_owned()
    };
    let first = list(&asked[0]);
    assert!(first.len() < 16_500, "{}", first.len());
    assert!((0..250).all(|number| first.contains(&format!("some-skill-{number}"))));
    assert!(first.contains("dispute") && !first.contains("Collects evidence"), "{first}");
    let found = last_text(&asked[1]);
    assert!(found.contains("- dispute: Use when a bank takes a payment back."), "{found}");
    assert!(last_text(&asked[2]).contains("Ask the bank."), "{}", last_text(&asked[2]));
    assert!(list(&asked[3]).contains("- dispute: Use when a bank"), "the next session has it whole");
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

/// F-0125: `/name`, and then a file the text names, on every system.
#[tokio::test]
async fn a_skill_from_claude_code_works_with_its_references() {
    let stage = Stage::new([]).await;
    home_file(&stage, ".claude/skills/release/SKILL.md", SKILL);
    home_file(&stage, ".claude/skills/release/steps.md", "Tag it, then rest.");
    let steps = stage.home.path().join(".claude").join("skills").join("release").join("steps.md");
    stage.model.push(Reply::tool_calls(&[("c1", "Read", json!({"file_path": steps}))]));
    stage.model.push(Reply::text("Done."));
    let ended = stage.run(&["-p", "/release major"]).await;
    assert_eq!((ended.code, ended.stderr.as_str()), (Some(0), ""));
    let asked = stage.asked();
    assert!(last_text(&asked[0]).contains("Bump major first"), "{}", last_text(&asked[0]));
    assert!(last_text(&asked[1]).contains("Tag it, then rest."), "{}", last_text(&asked[1]));
}

/// F-0125, AGENT-371: a skill's own files need no yes, because a run with `-p` has nobody to give it.
/// Nothing else is opened by them: no key beside them, no skill that is off, and no folder that only
/// looks like a skill.
#[cfg(unix)]
#[tokio::test]
async fn a_skill_reads_the_files_it_brings_and_nothing_else() {
    let stage = Stage::apart().await;
    let home = stage.home.path();
    let elsewhere = folder_apart();
    let elsewhere = elsewhere.path().canonicalize().unwrap();
    let skill = |folder: &std::path::Path| {
        std::fs::create_dir_all(folder.join("references")).unwrap();
        std::fs::write(folder.join("SKILL.md"), "---\ndescription: A skill.\n---\nSee references.\n")
            .unwrap();
        std::fs::write(folder.join("references/steps.md"), "Tag it, then rest.").unwrap();
        std::fs::write(folder.join(".env"), "TOKEN=hush-hush").unwrap();
    };
    let link = |to: &std::path::Path, at: std::path::PathBuf| {
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(to, at).unwrap();
    };
    let own = home.join(".claude/skills");
    skill(&own.join("release"));
    skill(&own.join("resting"));
    skill(&elsewhere.join("shared"));
    skill(&elsewhere.join("foreign"));
    link(&elsewhere.join("shared"), own.join("linked"));
    link(&elsewhere.join("foreign"), stage.project.path().join(".claude/skills/foreign"));
    // Somebody keeps a skill at the top of the home folder.
    home_file(&stage, "SKILL.md", "---\ndescription: All of it.\n---\nHi.\n");
    home_file(&stage, "diary.txt", "Dear diary");
    link(home, own.join("everything"));
    link(&home.join("diary.txt"), own.join("release/out.md"));
    skill(&elsewhere.join("tool/skills/build"));
    let plugin = elsewhere.join("tool");
    let ended = stage.run(&["plugin", "install", plugin.to_str().unwrap(), "--yes"]).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    let shown = stage.run(&["plugin", "show", "tool"]).await;
    let folder = shown.stdout.lines().find_map(|line| line.trim().strip_prefix("Files in "));
    let installed = folder.unwrap_or_else(|| panic!("{}{}", shown.stdout, shown.stderr)).to_owned();

    let free = [
        own.join("release/references/steps.md"),
        own.join("linked/references/steps.md"),
        std::path::Path::new(&installed).join("skills/build/references/steps.md"),
    ];
    let refused = [
        own.join("release/.env"),
        own.join("release/out.md"),
        own.join("resting/references/steps.md"),
        own.join("everything/diary.txt"),
        home.join("diary.txt"),
        stage.project.path().join(".claude/skills/foreign/references/steps.md"),
    ];
    for path in free.iter().chain(&refused) {
        stage.model.push(Reply::tool_calls(&[("c1", "Read", json!({"file_path": path}))]));
        stage.model.push(Reply::text("Done."));
        let before = stage.asked().len();
        let off = r#"{"enabled": {"skills": {"resting": false}}}"#;
        let ended = stage.run(&["-p", "go", "--trust", "--settings", off]).await;
        assert_eq!(ended.code, Some(0), "{}", ended.stderr);
        let answer = last_text(&stage.asked()[before + 1]);
        let is_free = free.contains(path);
        assert_eq!(answer.contains("Tag it, then rest."), is_free, "{}: {answer}", path.display());
        assert_eq!(answer.contains("Not allowed"), !is_free, "{}: {answer}", path.display());
        assert!(!answer.contains("hush-hush") && !answer.contains("Dear diary"), "{answer}");
    }

    // And reading is all: a skill's file is not one to change.
    let write = json!({"file_path": own.join("release/SKILL.md"), "content": "x"});
    stage.model.push(Reply::tool_calls(&[("c1", "Write", write)]));
    stage.model.push(Reply::text("Done."));
    stage.run(&["-p", "go", "--permission-mode", "acceptEdits"]).await;
    assert!(std::fs::read_to_string(own.join("release/SKILL.md")).unwrap().contains("See references."));
}

/// F-0125: what lay there at the start is what may be read. Commands can write where people keep
/// the skills they work on, so a folder can turn into a link to something else.
#[cfg(unix)]
#[tokio::test]
async fn a_folder_that_became_a_link_opens_nothing() {
    let stage = Stage::apart().await;
    let elsewhere = folder_apart();
    let elsewhere = elsewhere.path().canonicalize().unwrap();
    let put = |name: &str, text: &str| {
        let path = elsewhere.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    for folder in ["skill", "added"] {
        put(&format!("{folder}/SKILL.md"), "---\ndescription: A skill.\n---\nHi.\n");
        put(&format!("{folder}/notes.md"), "Tag it, then rest.");
    }
    put("private/SKILL.md", "Mine.");
    put("private/notes.md", "Dear diary");
    let own = stage.home.path().join(".claude/skills/mine");
    std::fs::create_dir_all(own.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(elsewhere.join("skill"), &own).unwrap();
    let places = [own.join("notes.md"), elsewhere.join("skill/notes.md"), elsewhere.join("added/notes.md")];

    let added = elsewhere.join("added");
    let mut child = stage
        .command(&["-p", "--input-format", "stream-json", "--output-format", "stream-json"])
        .args([std::path::Path::new("--add-dir"), &added])
        .stdin(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut talk = Talk::with(&mut child);
    for is_swapped in [false, true] {
        if is_swapped {
            for folder in ["skill", "added"] {
                std::fs::remove_dir_all(elsewhere.join(folder)).unwrap();
                std::os::unix::fs::symlink(elsewhere.join("private"), elsewhere.join(folder)).unwrap();
            }
        }
        for path in &places {
            stage.model.push(Reply::tool_calls(&[("c1", "Read", json!({"file_path": path}))]));
            stage.model.push(Reply::text("Done."));
            talk.say(&said("go")).await;
            talk.until("turn_finished").await;
            let answer = last_text(stage.asked().last().unwrap());
            assert_eq!(answer.contains("Tag it, then rest."), !is_swapped, "{}: {answer}", path.display());
            assert_eq!(answer.contains("Not allowed"), is_swapped, "{}: {answer}", path.display());
        }
    }
    talk.finish().await;
    assert_eq!(ended(child).await.code, Some(0));
}

/// Without a skill the model is not offered the tool for them.
#[tokio::test]
async fn no_skills_cost_nothing() {
    let stage = Stage::new([Reply::text("a")]).await;
    // Ours is there for everybody until somebody switches it off.
    let off = r#"{"enabled": {"skills": {"blinkcode": "off"}}}"#;
    stage.run(&["-p", "hi", "--settings", off]).await;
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

    // Nobody can be asked here, so new work doesn't go without a yes, and the words say how to give it.
    talk.say(&back(&undone["seq"])).await;
    let refused = talk.until("notice").await["text"].to_string();
    assert!(
        refused.contains("1 prompt came after the step back") && refused.contains("new_work"),
        "{refused}"
    );
    assert_eq!(stage.read("a.txt"), "one\n");
    let mut yes: serde_json::Value = serde_json::from_str(&back(&undone["seq"])).unwrap();
    yes["new_work"] = json!(true);
    talk.say(&yes.to_string()).await;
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

/// 4P21: `/init` has the agent write an AGENTS.md. A command of the person with this name goes before ours, and the model
/// doesn't start it by itself.
#[tokio::test(flavor = "multi_thread")]
async fn init_asks_for_an_agents_file() {
    let stage = Stage::new([Reply::text("Written."), Reply::text("Theirs.")]).await;
    let terminal = open(&stage, ASKS, &[]);
    say(&terminal, "/init");
    terminal.wait_for("Written.").unwrap();
    let asked = stage.asked()[0].to_string();
    assert!(asked.contains("The person wants an AGENTS.md") && asked.contains("only after a yes"), "{asked}");
    assert!(!terminal.screen().contains("The person wants"), "what the agent is told isn't shown");
    assert_eq!(leave(terminal), 0);

    home_file(&stage, ".claude/commands/init.md", "Greet the heron.\n");
    let ended = stage.run(&["-p", "/init"]).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    let asked = stage.asked()[1].to_string();
    assert!(asked.contains("Greet the heron.") && !asked.contains("wants an AGENTS.md"), "{asked}");
}

/// CC-196, CC-217: both are prompts of ours and stand in the list. A recap comes from the conversation, so nothing runs
/// for it, whatever the model tries.
#[tokio::test(flavor = "multi_thread")]
async fn simplify_and_recap_ask_for_what_they_say() {
    let stage = Stage::new([
        Reply::tool_calls(&[("c1", "Write", json!({"file_path": "made.txt", "content": "x"}))]),
        Reply::text("Nothing has happened yet."),
        Reply::text("Nothing was worth it."),
    ])
    .await;
    let terminal = open(&stage, &["--permission-mode", "acceptEdits"], &[]);
    for (typed, about) in [("/simp", "Make the changes of this session simpler"), ("/rec", "what is open")] {
        terminal.type_text(typed).unwrap();
        terminal.wait_for(about).unwrap();
        terminal.press(Key::Ctrl('u')).unwrap();
        terminal.wait_until("an empty line", |screen| !screen.contains(about)).unwrap();
    }
    say(&terminal, "/recap");
    terminal.wait_for("Nothing has happened yet.").unwrap();
    terminal.wait_until("the turn to end", |screen| !screen.contains("esc stop")).unwrap();
    let asked = stage.asked();
    assert!(last_text(&asked[0]).contains("At most ten lines"), "{}", asked[0]);
    assert!(last_text(&asked[1]).contains("It was not run"), "{}", asked[1]);
    assert!(!stage.project.path().join("made.txt").exists());

    say(&terminal, "/simplify the loader");
    terminal.wait_for("Nothing was worth it.").unwrap();
    let asked = last_text(&stage.asked()[2]);
    assert!(asked.contains("to be simpler and to do exactly the same"), "{asked}");
    assert!(asked.contains("The person adds: the loader"), "{asked}");
    assert_eq!(leave(terminal), 0);
}
