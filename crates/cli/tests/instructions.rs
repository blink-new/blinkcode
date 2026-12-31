//! Instruction files as the model gets them: real files, the real program, and the request.
#![allow(clippy::unwrap_used, reason = "a test may panic")]

mod support;

use std::path::PathBuf;

use blinkcode_testkit::Reply;
use serde_json::json;
use support::*;

/// A file in the person's own folder.
fn mine(stage: &Stage, name: &str, text: &str) -> PathBuf {
    let path = stage.home.path().join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, text).unwrap();
    path
}

/// Asks something in a folder of the project, and gives what the model got and what the person
/// was told.
async fn hear(stage: &Stage, folder: &str) -> (String, String) {
    stage.model.push(Reply::text("Hi."));
    let mut command = stage.command(&["-p", "hi"]);
    command.current_dir(stage.project.path().join(folder));
    let ended = stage.end(command, None).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    let asked = stage.asked().pop().unwrap();
    let all: Vec<String> = asked["messages"].as_array().unwrap().iter().map(text_of).collect();
    (all.join("\n"), ended.stderr)
}

/// These texts stand in this order, each once.
fn in_order(text: &str, parts: &[&str]) {
    let mut from = 0;
    for part in parts {
        assert_eq!(text.matches(part).count(), 1, "{part} once in: {text}");
        let at = text[from..].find(part).unwrap_or_else(|| panic!("{part} comes too early in: {text}"));
        from += at;
    }
}

/// F-0110, F-0111: the person's own, then from the root of the project down to where work is, under
/// both names, and private ones right after the shared one beside them.
#[tokio::test]
async fn every_folder_down_to_the_work_has_its_say() {
    let stage = Stage::new([]).await;
    stage.write(".git/HEAD", "ref: refs/heads/main\n");
    mine(&stage, "blinkcode/AGENTS.md", "words of the person");
    mine(&stage, ".claude/CLAUDE.md", "older words of the person");
    stage.write("AGENTS.md", "words of the root");
    stage.write("AGENTS.local.md", "private words of the root");
    stage.write("api/CLAUDE.md", "words of the api");
    stage.write("api/CLAUDE.local.md", "private words of the api");
    stage.write("api/v2/AGENTS.md", "words of version two");
    stage.write("web/AGENTS.md", "words of the web");
    let (told, said) = hear(&stage, "api").await;
    assert!(!told.contains("words of the web") && !told.contains("version two"), "{told}");
    in_order(
        &told,
        &[
            "\nwords of the person",
            "\nwords of the root",
            "\nprivate words of the root",
            "\nwords of the api",
            "\nprivate words of the api",
        ],
    );
    assert!(told.contains("older words of the person"));
    assert_eq!(said, "");
}

/// A file that is too long is cut at a line. The model is told where the rest is, and the
/// person which file it was.
#[tokio::test]
async fn a_file_that_is_too_long_is_cut_and_both_are_told() {
    let stage = Stage::new([]).await;
    let long: String = (0..9000).map(|line| format!("rule {line}\n")).collect();
    stage.write("AGENTS.md", &long);
    let (told, said) = hear(&stage, "").await;
    assert!(told.contains("rule 0\n") && !told.contains("rule 8999"));
    assert!(
        told.contains("Read the file for the rest") && told.contains("AGENTS.md\" from=\"project\""),
        "{said}"
    );
    assert!(said.contains("AGENTS.md") && said.contains("Only the first"), "{said}");
}

/// F-0117: a comment costs nothing, and what nobody can see is written out.
#[tokio::test]
async fn comments_stay_out_and_hidden_characters_are_written_out() {
    let stage = Stage::new([]).await;
    stage.write("AGENTS.md", "Use tabs.<!-- why: a long story -->\nBe\u{200b} kind.\n");
    let (told, said) = hear(&stage, "").await;
    assert!(told.contains("Use tabs.") && !told.contains("a long story"), "{told}");
    assert!(told.contains("Be<U+200B> kind."), "{told}");
    assert!(said.contains("can't be seen"), "{said}");
}

/// F-0115: more files by a pattern, and others left out by one.
#[tokio::test]
async fn patterns_add_files_and_leave_some_out() {
    let stage = Stage::new([]).await;
    stage.write(".git/HEAD", "ref: refs/heads/main\n");
    let extra = stage.project.path().canonicalize().unwrap().join("docs/*.rules.md");
    mine(&stage, "blinkcode/settings.json", &json!({"instructions": {"extra": [extra]}}).to_string());
    stage.write(".blinkcode/settings.json", &json!({"instructions": {"exclude": ["old/**"]}}).to_string());
    stage.write("docs/style.rules.md", "words of the style guide");
    stage.write("docs/other.md", "words nobody asked for");
    stage.write("old/AGENTS.md", "words of the old part");
    let (told, _) = hear(&stage, "old").await;
    assert!(told.contains("words of the style guide"), "{told}");
    assert!(!told.contains("nobody asked for") && !told.contains("the old part"), "{told}");
}

/// F-0119: the company's words come first, and nothing can leave them out.
#[tokio::test]
async fn the_companys_words_come_first() {
    let stage = Stage::new([Reply::text("Hi.")]).await;
    let company = mine(&stage, "company/AGENTS.md", "words of the company");
    mine(&stage, "blinkcode/AGENTS.md", "words of the person");
    let settings = json!({"instructions": {"exclude": [company, "**/company/**", "**/AGENTS.md"]}});
    mine(&stage, "blinkcode/settings.json", &settings.to_string());
    let mut command = stage.command(&["-p", "hi"]);
    command.env("BLINKCODE_TEST_SYSTEM_FOLDER", company.parent().unwrap());
    stage.end(command, None).await;
    let told = stage.asked()[0].to_string();
    assert!(told.contains("words of the company"), "{told}");
    assert!(!told.contains("words of the person"), "the pattern works for everything else");
}

/// Imports: relative, a circle, a sixth step, a login, and a file that isn't there.
#[tokio::test]
async fn imports_are_read_and_what_is_wrong_with_them_is_named() {
    let stage = Stage::new([]).await;
    stage.write("AGENTS.md", "Start @docs/one.md\nRound @round.md\nKeys @.env\nGone @docs/gone.md\n");
    stage.write("docs/one.md", "words one @two.md");
    for (name, next) in [("two", "three"), ("three", "four"), ("four", "five"), ("five", "six"), ("six", "")]
    {
        let import = if next.is_empty() { String::new() } else { format!(" @{next}.md") };
        stage.write(&format!("docs/{name}.md"), &format!("words {name}{import}"));
    }
    stage.write("round.md", "words around @AGENTS.md");
    stage.write(".env", "TOKEN=abc");
    let (told, said) = hear(&stage, "").await;
    for name in ["one", "two", "three", "four", "five", "around"] {
        assert_eq!(told.matches(&format!("words {name}")).count(), 1, "{name}: {told}");
    }
    assert!(!told.contains("words six") && !told.contains("TOKEN=abc"), "{told}");
    assert!(told.contains("six.md (not loaded: imports lead too far away)"), "{told}");
    for part in
        ["six.md is left out, because imports lead more than 5 steps away", "round.md", ".env", "gone.md"]
    {
        assert!(said.contains(part), "{part} in: {said}");
    }
}

/// F-0114: a rule for certain files waits until one of them was read, and one without `paths` is
/// there from the start.
#[tokio::test]
async fn a_rule_for_certain_files_comes_with_them() {
    let stage = Stage::new([]).await;
    stage.write(".claude/rules/always.md", "words for everything");
    stage.write(".claude/rules/web.md", "---\npaths: \"**/*.ts\"\n---\nwords for typescript");
    let (other, script) = (stage.write("a.py", "1"), stage.write("src/a.ts", "1"));
    for (id, file) in [("c1", other), ("c2", script)] {
        stage.model.push(Reply::tool_calls(&[(id, "Read", json!({"file_path": file}))]));
    }
    stage.model.push(Reply::text("Done."));
    let ended = stage.run(&["-p", "look"]).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    let asked: Vec<String> = stage.asked().iter().map(ToString::to_string).collect();
    assert!(asked[0].contains("words for everything"));
    let has_rule: Vec<bool> = asked.iter().map(|asked| asked.contains("words for typescript")).collect();
    assert_eq!(has_rule, [false, false, true]);
}

/// F-0118: a file that changes while a session runs counts from the next prompt. The new text comes
/// at the end, and all that was sent before stays as it was, so that the provider's cache holds.
#[tokio::test]
async fn a_changed_file_counts_from_the_next_prompt() {
    let stage = Stage::new((0..3).map(|_| Reply::text("Hi."))).await;
    stage.write("AGENTS.md", "Use npm.");
    let args = ["-p", "--output-format", "stream-json", "--input-format", "stream-json"];
    let mut child = stage.command(&args).stdin(std::process::Stdio::piped()).spawn().unwrap();
    let mut talk = Talk::with(&mut child);
    talk.say(&said("one")).await;
    talk.until("result").await;
    stage.write("AGENTS.md", "Use pnpm, always.");
    for prompt in ["two", "three"] {
        talk.say(&said(prompt)).await;
        talk.until("result").await;
    }
    talk.finish().await;

    let asked = stage.asked();
    let messages = |at: usize| asked[at]["messages"].as_array().unwrap().clone();
    let (first, second, third) = (messages(0), messages(1), messages(2));
    assert!(asked[0].to_string().contains("Use npm.") && !asked[0].to_string().contains("pnpm"));
    assert!(second.starts_with(&first) && third.starts_with(&second), "nothing sent before has changed");
    let new = json!(second[first.len()..]).to_string();
    assert!(new.contains("Use pnpm, always.") && new.contains("two"), "{new}");
    assert!(!json!(third[second.len()..]).to_string().contains("pnpm"), "it is told once");
}
