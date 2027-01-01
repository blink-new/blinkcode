//! The next prompt in gray, in the real program: who is asked for it, and who never is.
#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "a test that can't start its program should fail")]

mod support;

use blinkcode_testkit::{
    Key, Reply, Terminal,
    look::{Marks as _, is_idle},
};
use serde_json::{Value, json};
use support::{person::*, *};

const LARGE: &str = "zai/glm-5.4";
const SMALL: &str = "zai/glm-5.3-flash";
const ELSEWHERE: &str = "deepseek/deepseek-v4.1-flash";

async fn stage(replies: &[&str]) -> Stage {
    let stage = Stage::new(replies.iter().map(|text| Reply::text(text))).await;
    stage.has_models(&[(LARGE, 200_000), (SMALL, 200_000), (ELSEWHERE, 200_000), (MODEL, 200_000)]);
    stage
}

fn settings(stage: &Stage, settings: &Value) {
    let folder = stage.home.path().join("blinkcode");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("settings.json"), settings.to_string()).unwrap();
}

fn begins(stage: &Stage, model: &str, more: &[(&str, &str)]) -> Terminal {
    let terminal = open(stage, ASKS, &[&[("BLINKCODE_MODEL", model)], more].concat());
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    say(&terminal, "fix the typo");
    terminal.wait_for("It is not committed yet.").unwrap();
    terminal
}

fn models(stage: &Stage) -> Vec<String> {
    stage.asked().iter().map(|request| request["model"].as_str().unwrap().to_owned()).collect()
}

/// F-0212: the small model of the same maker, Tab and Enter.
#[tokio::test(flavor = "multi_thread")]
async fn it_stands_in_the_empty_prompt() {
    let stage = stage(&["Fixed. It is not committed yet.", "commit it", "Committed.", "NONE"]).await;
    let terminal = begins(&stage, LARGE, &[]);
    terminal.wait_for("tab use it").unwrap();
    assert!(terminal.screen().marks("commit it"), "{}", terminal.screen());
    assert_eq!(models(&stage), [LARGE, SMALL]);
    let asked = &stage.asked()[1];
    assert!(asked.get("tools").is_none() && asked["max_tokens"].as_u64() == Some(80), "{asked}");
    terminal.press(Key::Tab).unwrap();
    terminal.wait_until("it in the prompt", |screen| !screen.contains("tab use it")).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(300));
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("Committed.").unwrap();
    let asked = stage.asked();
    assert_eq!((asked[2]["model"].as_str().unwrap(), last_text(&asked[2]).as_str()), (LARGE, "commit it"));
}

/// Nobody gets a word who didn't have the conversation, unless the person named them. And off is off.
#[tokio::test(flavor = "multi_thread")]
async fn who_reads_the_words() {
    let claude = [("CLAUDE_CODE_ENABLE_PROMPT_SUGGESTION", "false")];
    for (model, set, env, reader) in [
        (MODEL, json!({}), &[][..], None),
        (LARGE, json!({"promptSuggestions": false}), &[], None),
        (LARGE, json!({}), &claude, None),
        (MODEL, json!({"smallModel": ELSEWHERE}), &[], Some(ELSEWHERE)),
        // A name that nobody has is no reason to ask somebody else.
        (LARGE, json!({"smallModel": "nobody/has-it"}), &[], None),
    ] {
        let stage = stage(&["Fixed. It is not committed yet.", "commit it"]).await;
        settings(&stage, &set);
        let terminal = begins(&stage, model, env);
        if let Some(reader) = reader {
            terminal.wait_for("tab use it").unwrap();
            assert_eq!(models(&stage), [model, reader], "{set}");
        } else {
            std::thread::sleep(std::time::Duration::from_millis(700));
            assert_eq!(models(&stage), [model], "{set}");
            assert!(!terminal.screen().contains("use it"), "{}", terminal.screen());
        }
    }
}

/// How many were not wanted is known to the next program, too.
#[tokio::test(flavor = "multi_thread")]
async fn what_nobody_takes_is_counted() {
    let stage = stage(&["Fixed. It is not committed yet.", "commit it"]).await;
    let terminal = begins(&stage, LARGE, &[]);
    terminal.wait_for("tab use it").unwrap();
    terminal.type_text("no").unwrap();
    let file = stage.home.path().join("blinkcode");
    let count = || {
        let found = walk(&file).into_iter().find(|path| path.ends_with("unwanted-suggestions"));
        found.and_then(|path| std::fs::read_to_string(path).ok())
    };
    let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while count().is_none() {
        assert!(std::time::Instant::now() < until, "nothing was written");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert_eq!(count().unwrap(), "1");
}

fn walk(folder: &std::path::Path) -> Vec<std::path::PathBuf> {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path());
    entries.flat_map(|path| if path.is_dir() { walk(&path) } else { vec![path] }).collect()
}
