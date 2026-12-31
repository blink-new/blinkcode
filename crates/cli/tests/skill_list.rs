//! What the model hears of many skills, through the real program.
#![allow(clippy::unwrap_used, reason = "only tests use this")]

mod support;

use blinkcode_testkit::Reply;
use serde_json::{Value, json};
use support::*;

/// `count` skills of the person, each with 400 letters about it.
fn many(stage: &Stage, count: usize) {
    for number in 0..count {
        let folder = stage.home.path().join(".claude/skills").join(format!("skill-{number:03}"));
        std::fs::create_dir_all(&folder).unwrap();
        let about = format!("Number {number} of ours. {}", "It does one thing. ".repeat(20));
        std::fs::write(folder.join("SKILL.md"), format!("---\ndescription: {about}\n---\nDo {number}.\n"))
            .unwrap();
    }
}

fn list(request: &Value) -> String {
    let text = text_of(&request["messages"][1]);
    let (_, list) = text.split_once("<skills>\n").unwrap_or_else(|| panic!("no list in {text}"));
    list.split_once("</skills>").unwrap().0.to_owned()
}

fn with_words(list: &str) -> usize {
    list.lines().filter(|line| line.starts_with("- ") && line.contains(": ")).count()
}

/// F-0127, AGENT-368: with 300 skills every name is there, most keep words, and nobody has to
/// guess what is missing. The very first start knows no more of the model than its name.
#[tokio::test]
async fn three_hundred_skills_keep_their_names_and_words() {
    let stage = Stage::new((0..3).map(|_| Reply::text("ok"))).await;
    many(&stage, 300);
    let first = stage.run(&["-p", "go"]).await;
    let second = stage.run(&["-p", "/skill-299"]).await;
    let third = stage.run(&["-p", "go"]).await;
    let lists: Vec<String> = stage.asked().iter().map(list).collect();
    for list in &lists {
        assert_eq!(list.lines().filter(|line| line.starts_with("- skill-")).count(), 300);
        assert!(
            with_words(list) >= 50 && list.len() <= 4_000 * 4 + 200,
            "{} {}",
            with_words(list),
            list.len()
        );
    }
    assert_eq!(lists[0], lists[1], "the first start waited for the size of the window");
    let whole = |list: &str| list.lines().any(|line| line.starts_with("- skill-299: ") && line.len() > 400);
    assert_eq!((whole(&lists[1]), whole(&lists[2])), (false, true), "used last, so it stays whole");
    let told = [&first, &second, &third].map(|ended| ended.stderr.matches("by name only").count());
    assert_eq!(told, [0, 1, 0], "{}", second.stderr);
}

/// The size of the window that counts is the person's own, and a large one isn't filled.
#[tokio::test]
async fn the_list_follows_the_window_up_to_a_limit() {
    let stage = Stage::new((0..3).map(|_| Reply::text("ok"))).await;
    many(&stage, 300);
    let mut sizes = Vec::new();
    for window in [32_000, 200_000, 2_000_000] {
        let own = json!({"models": {MODEL: {"contextWindow": window}}}).to_string();
        let ended = stage.run(&["-p", "go", "--settings", &own]).await;
        assert_eq!(ended.code, Some(0), "{}", ended.stderr);
        sizes.push(list(stage.asked().last().unwrap()).len());
    }
    assert!(sizes.is_sorted() && sizes[0] < 6_000 && sizes[1] < 16_200 && sizes[2] < 32_200, "{sizes:?}");
}

/// A few words find a skill whose description the model never saw.
#[tokio::test]
async fn words_find_a_skill() {
    let stage = Stage::new([]).await;
    many(&stage, 300);
    let folder = stage.home.path().join(".claude/skills/zebra");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("SKILL.md"), "---\ndescription: Turns invoices into tables.\n---\nCount.\n")
        .unwrap();
    for name in ["invoice tables", "zebra", "qwertz"] {
        stage.model.push(Reply::tool_calls(&[("c1", "Skill", json!({"skill": name}))]));
    }
    stage.model.push(Reply::text("ok"));
    stage.run(&["-p", "go"]).await;
    let asked = stage.asked();
    let found = last_text(&asked[1]);
    assert!(found.contains("Of 301 skills these fit best:\n- zebra: Turns invoices into tables."), "{found}");
    assert!(last_text(&asked[2]).contains("Count."));
    assert!(last_text(&asked[3]).contains("None of the 301 fits"), "{}", last_text(&asked[3]));
    let start = &asked[0]["messages"][1];
    assert!(asked.iter().all(|request| request["messages"][1] == *start), "the list stays as it was");
}
