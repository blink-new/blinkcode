//! What somebody chooses in `/model` and `/effort` counts for new sessions, too: the real program, with nothing
//! but the person's own settings between one start and the next.
#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "a test that can't start its program should fail")]

mod support;

use blinkcode_testkit::{Key, Reply, Terminal, look::is_idle};
use serde_json::{Value, json};
use support::{person::*, *};

const USUAL: &str = "deepseek/deepseek-v4.1-flash-1214";
const KIMI: &str = "moonshotai/kimi-k3.2-flash";
const GLM: &str = "zai/glm-5.4";
/// Nothing in the environment says which model to use.
const NO_WISH: (&str, &str) = ("BLINKCODE_MODEL", "");

async fn stage() -> Stage {
    let stage = Stage::new([]).await;
    stage.has_models(&[(USUAL, 200_000), (KIMI, 200_000), (GLM, 200_000)]);
    stage
}

fn mine(stage: &Stage) -> Value {
    let text = std::fs::read_to_string(stage.home.path().join("blinkcode/settings.json")).unwrap_or_default();
    serde_json::from_str(&text).unwrap_or_default()
}

fn put(stage: &Stage, name: &str, settings: &Value) {
    let file = stage.home.path().join(name);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, settings.to_string()).unwrap();
}

fn begin(stage: &Stage, args: &[&str]) -> Terminal {
    let terminal = open(stage, args, &[NO_WISH]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    terminal
}

/// Which model answers in a new session, and what the program says beside it.
async fn new_session(stage: &Stage, args: &[&str]) -> (String, String) {
    stage.model.push(Reply::text("Hi."));
    let mut command = stage.command(&[&["-p", "hi"], args].concat());
    command
        .env_remove("BLINKCODE_MODEL")
        .env("BLINKCODE_TEST_SYSTEM_FOLDER", stage.home.path().join("company"));
    let ended = stage.end(command, None).await;
    assert_eq!((ended.code, ended.stdout.as_str()), (Some(0), "Hi.\n"), "{}", ended.stderr);
    (stage.asked().last().unwrap()["model"].as_str().unwrap().to_owned(), ended.stderr)
}

/// The name typed behind the command, and Enter in the list.
#[tokio::test(flavor = "multi_thread")]
async fn what_is_chosen_counts_for_new_sessions() {
    let stage = stage().await;
    assert_eq!(new_session(&stage, &[]).await.0, USUAL);
    let terminal = begin(&stage, &[]);
    say(&terminal, &format!("/model {KIMI}"));
    wait_for_words(&terminal, ", also for new sessions");
    assert_eq!(mine(&stage)["model"], KIMI);
    say(&terminal, "/effort high");
    wait_for_words(&terminal, "Thinking high, also for new sessions");
    assert_eq!(leave(terminal), 0);
    assert_eq!(new_session(&stage, &[]).await.0, KIMI);
    assert!(stage.asked().last().unwrap().to_string().contains("\"high\""), "the level as well");

    let terminal = begin(&stage, &[]);
    terminal.type_text("/model glm").unwrap();
    terminal.wait_for_marked(GLM).unwrap();
    terminal.press(Key::Enter).unwrap();
    wait_for_words(&terminal, ", also for new sessions");
    assert_eq!(leave(terminal), 0);
    assert_eq!(new_session(&stage, &[]).await.0, GLM);

    // One that isn't there changes nothing.
    let terminal = begin(&stage, &[]);
    say(&terminal, "/model no/such-model");
    wait_for_words(&terminal, "There is no model no/such-model.");
    assert_eq!(leave(terminal), 0);
    assert_eq!(mine(&stage)["model"], GLM);
}

/// What the command line says is for that session. Of two windows the last choice counts for new ones, and each
/// keeps its own.
#[tokio::test(flavor = "multi_thread")]
async fn a_wish_at_the_start_is_for_one_session_and_two_windows_keep_theirs() {
    let stage = stage().await;
    put(&stage, "blinkcode/settings.json", &json!({"model": KIMI}));
    assert_eq!(new_session(&stage, &["--model", GLM, "--effort", "low"]).await.0, GLM);
    assert_eq!(mine(&stage), json!({"model": KIMI}));
    assert_eq!(new_session(&stage, &[]).await.0, KIMI);

    let (first, second) = (begin(&stage, &[]), begin(&stage, &[]));
    say(&first, &format!("/model {GLM}"));
    wait_for_words(&first, ", also for new sessions");
    say(&second, &format!("/model {USUAL}"));
    wait_for_words(&second, ", also for new sessions");
    stage.model.push(Reply::text("Still the first."));
    say(&first, "go");
    first.wait_for("Still the first.").unwrap();
    assert_eq!(stage.asked().last().unwrap()["model"], GLM);
    assert_eq!(leave(second), 0);
    drop(first);
    assert_eq!(new_session(&stage, &[]).await.0, USUAL);
}

/// Where something stronger decides, that is said, and nothing is promised.
#[tokio::test(flavor = "multi_thread")]
async fn a_stronger_wish_is_named() {
    let stage = stage().await;
    let terminal = open(&stage, &[], &[("BLINKCODE_MODEL", GLM)]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    say(&terminal, &format!("/model {KIMI}"));
    wait_for_words(&terminal, ", for this session. New ones use zai/glm-5.4: BLINKCODE_MODEL sets it");
    assert_eq!(leave(terminal), 0);

    put(&stage, "company/managed.json", &json!({"effort": "low"}));
    let company = stage.home.path().join("company");
    let terminal = open(&stage, &[], &[NO_WISH, ("BLINKCODE_TEST_SYSTEM_FOLDER", company.to_str().unwrap())]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    say(&terminal, "/effort high");
    wait_for_words(&terminal, "Thinking high, for this session. New ones use low: your company sets it");
    assert_eq!(leave(terminal), 0);
}

/// Without its key, or without the provider itself, the chosen model can't answer. Then the usual one does, and
/// one line says why. Somebody who asks for it at this start hears that it can't be.
#[tokio::test(flavor = "multi_thread")]
async fn a_provider_that_is_gone_gives_the_usual_model() {
    for (model, provider) in [("anthropic:claude-opus-5-6", "anthropic"), ("mine:small", "mine")] {
        let stage = stage().await;
        put(&stage, "blinkcode/settings.json", &json!({"model": model}));
        let (used, said) = new_session(&stage, &[]).await;
        assert_eq!(used, USUAL, "{said}");
        let why = format!("{provider} isn't connected any more, so this session uses {USUAL}");
        assert_eq!(said.matches(&why).count(), 1, "{said}");
        assert_eq!(mine(&stage)["model"], model, "it is there again when the provider is");

        let terminal = begin(&stage, &[]);
        wait_for_words(&terminal, &why);
        assert_eq!(leave(terminal), 0);
    }
    let stage = stage().await;
    let mut command = stage.command(&["-p", "hi", "--model", "anthropic:claude-opus-5-6"]);
    command.env_remove("BLINKCODE_MODEL");
    let ended = stage.end(command, None).await;
    assert_ne!(ended.code, Some(0), "{}", ended.stdout);
    assert!(stage.asked().is_empty());
}
