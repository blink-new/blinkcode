//! What a session costs, held to limits: a change that makes one dearer fails here.
//!
//! Each limit is what the program did on December 30, 2026, or better. Where that isn't good enough
//! yet, `WANTED` says what is, and the limit moves there with the change that gets there.
//! That every request keeps the one before is `the_start_of_every_request_stays_the_same`.

#![allow(clippy::unwrap_used, reason = "a test may panic")]

mod support;

use blinkcode_testkit::Reply;
use serde_json::{Value, json};
use support::{calls::*, *};

/// A request in the order in which a model reads it: the tools, then each message.
fn as_read(request: &Value) -> String {
    let messages = request["messages"].as_array().unwrap().iter().map(Value::to_string);
    std::iter::once(request["tools"].to_string()).chain(messages).collect()
}

/// For each request after the first, whether it begins with the whole one before. If not, the provider
/// reads everything from there on again, at up to fifty times the price.
fn keeps_the_last(stage: &Stage) -> Vec<bool> {
    let read: Vec<String> = stage.asked().iter().map(as_read).collect();
    read.windows(2).map(|pair| pair[1].starts_with(&pair[0])).collect()
}

async fn done(stage: &Stage, args: &[&str]) {
    let ended = stage.run(args).await;
    assert_eq!((ended.code, stage.model.replies_left()), (Some(0), 0), "{}{}", ended.stdout, ended.stderr);
}

/// The tools, the instructions and the first message, before a person's words cost anything.
///
/// DeepSeek counted 1,975 tokens for a first request of 6,967 bytes. All of our tools are in it: one that
/// came later would cost the whole conversation again, and that is more than their 600 tokens.
#[tokio::test]
async fn the_first_request_stays_small() {
    const MOST_BYTES: usize = 9_900;
    let stage = Stage::new([Reply::text("Hello.")]).await;
    done(&stage, &["-p", "go"]).await;
    let mut read = as_read(&stage.asked()[0]);
    // How long the folder's path is, which depends on the computer, costs nobody anything that we could save.
    let folder = stage.project.path();
    for folder in [folder.canonicalize().unwrap(), folder.to_owned()] {
        let written = Value::from(folder.to_str().unwrap().trim_start_matches(r"\\?\")).to_string();
        read = read.replace(written.trim_matches('"'), "/work");
    }
    assert!(read.contains("/work"), "the folder is named: {read}");
    let bytes = read.len();
    println!("the first request: {bytes} bytes");
    assert!(bytes <= MOST_BYTES, "{bytes} bytes before the first word");
}

/// A tool is looked for after some work. The answer stands behind the conversation, not in front of it.
#[tokio::test]
async fn looking_for_a_tool_keeps_the_history() {
    let stage = Stage::new([]).await;
    let read = ("Read", json!({"file_path": stage.write("notes.txt", "heron\n")}));
    let find = ("ToolSearch", json!({"query": "select:WebFetch"}));
    let calls = [read.clone(), read.clone(), find, read.clone(), read];
    plan(&stage, &calls);
    done(&stage, GO).await;
    let kept = keeps_the_last(&stage);
    println!("kept the last request: {kept:?}");
    assert_eq!(kept.len(), calls.len());
    assert!(kept.iter().all(|kept| *kept), "{kept:?}");
}

/// Somebody with many skills: the model has to learn that they are there, and with few of them what
/// each is for.
#[tokio::test]
async fn many_skills_stay_known_and_cheap() {
    // Nobody used one here. What was used is described, see `hundreds_of_skills_stay_a_short_list`, and
    // `Skill` finds the others by words.
    for (count, least_described, most_bytes) in [(40, 40, 25_600), (100, 0, 11_600), (1_000, 0, 25_600)] {
        let stage = Stage::new([Reply::text("Hello.")]).await;
        for n in 0..count {
            let folder = stage.home.path().join(format!(".claude/skills/skill-{n:04}"));
            std::fs::create_dir_all(&folder).unwrap();
            let words = "It explains each step and names the files that belong to it. ".repeat(5);
            let text = format!(
                "---\nname: skill-{n:04}\ndescription: Use for job number {n:04}. {words}\n---\n\nDo job {n}.\n"
            );
            std::fs::write(folder.join("SKILL.md"), text).unwrap();
        }
        done(&stage, &["-p", "go"]).await;
        let first = as_read(&stage.asked()[0]);
        let named = (0..count).filter(|n| first.contains(&format!("skill-{n:04}"))).count();
        let described = (0..count).filter(|n| first.contains(&format!("job number {n:04}"))).count();
        println!("{count} skills: {named} named, {described} described, {} bytes", first.len());
        assert_eq!(named, count);
        assert!(described >= least_described, "{described} of {count} say what they are for");
        assert!(first.len() <= most_bytes, "{} bytes for {count} skills", first.len());
    }
}

/// A model that asks for the same thing over and over pays for the answer each time.
#[tokio::test]
async fn an_equal_result_is_not_sent_without_end() {
    // WANTED: 1. A second equal result can say that nothing changed.
    const MOST_COPIES: usize = 40;
    const LINE: &str = "the heron stands in the reeds and waits";
    let stage = Stage::new([]).await;
    let path = stage.write("notes.txt", &format!("{LINE}\n"));
    plan(&stage, &vec![("Read", json!({"file_path": path})); 40]);
    done(&stage, GO).await;
    let copies = results(&stage).iter().filter(|result| result.contains(LINE)).count();
    println!("40 equal calls: {copies} whole copies, {} requests", stage.asked().len());
    assert!(copies <= MOST_COPIES);
}

/// What was read so far is lost if the program gives up while the provider is busy. Its waits grow, and
/// how long it goes on is for the clock: see `a_provider_that_always_says_one_second_is_waited_for`.
/// Here nobody waits, because each `retrying` is answered with `retry_now`.
#[tokio::test]
async fn a_provider_that_is_busy_for_long_is_survived() {
    const BUSY: usize = 14;
    let busy = Reply::error(429, json!({"error": {"message": "Slow down"}})).with_header("retry-after", "0");
    let stage = Stage::new(vec![busy; BUSY].into_iter().chain([Reply::text("Here.")])).await;
    let args = ["-p", "--input-format", "stream-json", "--output-format", "stream-json"];
    let mut child = stage.command(&args).stdin(std::process::Stdio::piped()).spawn().unwrap();
    let mut talk = Talk::with(&mut child);
    talk.say(&said("go")).await;
    for attempt in 1..=BUSY {
        assert_eq!(talk.until("retrying").await["attempt"], attempt);
        talk.say(r#"{"type":"retry_now"}"#).await;
    }
    assert_eq!(talk.until("result").await["result"], "Here.");
    talk.finish().await;
    assert_eq!(ended(child).await.code, Some(0));
}
