//! What somebody chooses in `/model` and `/effort` counts for new sessions, too: the real program, with nothing
//! but the person's own settings between one start and the next.
#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "a test that can't start its program should fail")]

mod support;

use blinkcode_testkit::{
    FakeModel, Key, Reply, Terminal,
    look::{is_idle, is_over},
};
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

/// A start without anybody at the screen, and what it says.
async fn fails(stage: &Stage, args: &[&str]) -> String {
    let mut command = stage.command(&[&["-p", "hi"], args].concat());
    command.env_remove("BLINKCODE_MODEL");
    let ended = stage.end(command, None).await;
    assert_ne!(ended.code, Some(0), "{}", ended.stdout);
    assert!(stage.asked().is_empty(), "nothing went anywhere: {}", ended.stderr);
    ended.stderr
}

/// A model can be chosen so that the code goes nowhere else. So the usual one takes its place only where somebody
/// reads that first. Without anybody at the screen, and with a prompt that goes out at once, the start fails and
/// says what to do.
#[tokio::test(flavor = "multi_thread")]
async fn a_provider_that_is_gone_gives_the_usual_model_only_at_the_screen() {
    for (model, provider, help) in [
        ("anthropic:claude-opus-5-6", "anthropic", "`blinkcode login anthropic`"),
        ("mine:small", "mine", "Set up `providers.mine` again, or use another model with `--model`."),
    ] {
        let stage = stage().await;
        put(&stage, "blinkcode/settings.json", &json!({"model": model}));
        let gone = format!("{provider} isn't connected any more");
        let said = fails(&stage, &[]).await;
        assert!(said.contains(&format!("{gone}, and your settings name {model}.")), "{said}");
        assert!(said.contains(help), "{said}");

        let terminal = open(&stage, &["fix the bug"], &[NO_WISH]);
        wait_for_words(&terminal, &gone);
        drop(terminal);
        assert!(stage.asked().is_empty(), "the prompt went out before anybody read it");

        let terminal = begin(&stage, &[]);
        wait_for_words(&terminal, &format!("{gone}, so this session uses {USUAL}"));
        stage.model.push(Reply::text("Hello."));
        say(&terminal, "hi");
        terminal.wait_for("Hello.").unwrap();
        assert_eq!(stage.asked().last().unwrap()["model"], USUAL);
        assert_eq!(leave(terminal), 0);
        assert_eq!(mine(&stage)["model"], model, "it is there again when the provider is");
    }
    // What somebody asks for at this start is never replaced.
    let stage = stage().await;
    let terminal = open(&stage, &["--model", "anthropic:claude-opus-5-6"], &[NO_WISH]);
    wait_for_words(&terminal, "blinkcode login anthropic");
    assert!(!terminal.screen().contains("so this session uses"), "{}", terminal.screen());
}

/// Months later Blink may have another name for it.
#[tokio::test(flavor = "multi_thread")]
async fn a_model_that_blink_no_longer_has_gives_the_usual_one_only_at_the_screen() {
    let stage = stage().await;
    // Somebody has looked at the list, so it is known which models there are.
    new_session(&stage, &[]).await;
    let before = stage.asked().len();
    put(&stage, "blinkcode/settings.json", &json!({"model": "zai/glm-4.9"}));
    let mut command = stage.command(&["-p", "hi"]);
    command.env_remove("BLINKCODE_MODEL");
    let ended = stage.end(command, None).await;
    assert_ne!(ended.code, Some(0), "{}", ended.stdout);
    let said = "Blink doesn't have zai/glm-4.9 any more, and your settings name zai/glm-4.9. Did you mean zai/glm-5.4? \
                Use another model with `--model`.";
    assert!(ended.stderr.contains(said), "{}", ended.stderr);
    assert_eq!(stage.asked().len(), before);

    let terminal = begin(&stage, &[]);
    wait_for_words(
        &terminal,
        &format!("Blink doesn't have zai/glm-4.9 any more, so this session uses {USUAL}"),
    );
    assert_eq!(leave(terminal), 0);
}

/// Somebody can be faster than the start. What they sent before they could read that another model answers comes
/// back into the prompt.
#[tokio::test(flavor = "multi_thread")]
async fn a_prompt_that_was_faster_than_the_line_comes_back() {
    let stage = stage().await;
    new_session(&stage, &[]).await;
    let before = stage.asked().len();
    put(&stage, "blinkcode/settings.json", &json!({"model": "zai/glm-4.9"}));
    // The list is asked for once more, and that takes a while.
    stage.model.route("/api/v1/ai/models", Reply::json(json!({"data": []})).hangs_after(0));
    let terminal = begin(&stage, &[]);
    say(&terminal, "the secret plan");
    wait_for_words(&terminal, &format!("so this session uses {USUAL}"));
    terminal
        .wait_until("the prompt to be back", |screen| {
            screen.lines().any(|line| line.contains('›') && line.contains("the secret plan"))
        })
        .unwrap();
    assert_eq!(stage.asked().len(), before, "nothing went out");
    stage.model.push(Reply::text("Now it is read."));
    std::thread::sleep(std::time::Duration::from_millis(300));
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("Now it is read.").unwrap();
    assert_eq!(leave(terminal), 0);
}

/// Several providers in one session: the file names each model so that the next start finds it, whichever
/// provider the session began with.
#[tokio::test(flavor = "multi_thread")]
async fn a_model_of_another_provider_is_found_again() {
    let stage = stage().await;
    let acme = FakeModel::start([]).await.unwrap();
    let models = json!({"data": [{"id": "small:8b"}, {"id": "org/coder"}]});
    acme.route("/v1/models", Reply::json(models));
    let place = json!({"acme": {"baseUrl": format!("{}/v1", acme.url())}});
    put(&stage, "blinkcode/settings.json", &json!({"providers": place}));
    let mut start = USUAL;
    for (named, kept) in [
        // From Blink to another one, and to a second model of that, whose own name has a colon.
        ("acme:org/coder", "acme:org/coder"),
        ("acme:small:8b", "acme:small:8b"),
        // And back, by the name that a session of the other one has for it.
        ("blink:zai/glm-5.4", GLM),
    ] {
        let terminal = begin(&stage, &[]);
        say(&terminal, &format!("/model {named}"));
        wait_for_words(&terminal, ", also for new sessions");
        assert_eq!(leave(terminal), 0);
        assert_eq!(mine(&stage)["model"], kept, "chosen as {named} in a session of {start}");
        let server = if kept == GLM { &stage.model } else { &acme };
        server.push(Reply::text("Hi."));
        let mut command = stage.command(&["-p", "hi"]);
        command.env_remove("BLINKCODE_MODEL");
        let ended = stage.end(command, None).await;
        assert_eq!(ended.stdout, "Hi.\n", "{}", ended.stderr);
        start = kept;
    }
    // Written by hand it is a name of Blink as well.
    put(&stage, "blinkcode/settings.json", &json!({"model": "blink:zai/glm-5.4"}));
    let (used, said) = new_session(&stage, &[]).await;
    assert_eq!((used.as_str(), said.contains("any more")), (GLM, false), "{said}");
}

/// A session goes on with the provider it had last, also when that was chosen in the middle of it. When that is gone,
/// nothing of the conversation goes to another one before somebody has read it.
#[tokio::test(flavor = "multi_thread")]
async fn a_session_goes_on_with_the_provider_it_had_last() {
    let stage = stage().await;
    let acme = FakeModel::start([]).await.unwrap();
    acme.route("/v1/models", Reply::json(json!({"data": [{"id": "org/coder"}]})));
    let place = json!({"acme": {"baseUrl": format!("{}/v1", acme.url())}});
    put(&stage, "blinkcode/settings.json", &json!({"providers": place}));
    let terminal = begin(&stage, &[]);
    say(&terminal, "/model acme:org/coder");
    wait_for_words(&terminal, ", also for new sessions");
    acme.push(Reply::text("From acme."));
    say(&terminal, "the first question");
    terminal.wait_until("the turn to end", |screen| is_over(screen, "From acme.")).unwrap();
    assert_eq!(leave(terminal), 0);

    put(&stage, "blinkcode/settings.json", &json!({"providers": place, "model": USUAL}));
    let goes_on = async || {
        let mut command = stage.command(&["-p", "go on", "--continue"]);
        command.env_remove("BLINKCODE_MODEL");
        stage.end(command, None).await
    };
    acme.push(Reply::text("Still acme."));
    let ended = goes_on().await;
    assert_eq!(ended.stdout, "Still acme.\n", "{}", ended.stderr);

    put(&stage, "blinkcode/settings.json", &json!({"model": USUAL}));
    let ended = goes_on().await;
    assert_ne!(ended.code, Some(0), "{}", ended.stdout);
    let why = "This session had the model acme:org/coder. acme isn't connected any more.";
    assert!(ended.stderr.contains(why), "{}", ended.stderr);
    assert!(stage.asked().is_empty(), "it went to somebody else");

    // With a task on the command line it would go out before anybody has read that.
    let terminal = open(&stage, &["--continue", "go on"], &[NO_WISH]);
    wait_for_words(&terminal, why);
    wait_for_words(&terminal, "use another model with --model");
    drop(terminal);
    assert!(stage.asked().is_empty(), "it went to somebody else");

    let terminal = begin(&stage, &["--continue"]);
    wait_for_words(&terminal, &format!("Not acme:org/coder as before, but {USUAL}: acme isn't connected"));
    stage.model.push(Reply::text("From Blink."));
    say(&terminal, "the last question");
    terminal.wait_for("From Blink.").unwrap();
    assert!(stage.asked().last().unwrap().to_string().contains("the first question"));
    assert_eq!(leave(terminal), 0);
}

/// The way back from a level: the last row of the list takes it out of the settings.
#[tokio::test(flavor = "multi_thread")]
async fn the_level_of_the_model_itself_is_the_last_row() {
    let stage = stage().await;
    put(&stage, "blinkcode/settings.json", &json!({"effort": "high", "model": KIMI}));
    let terminal = begin(&stage, &[]);
    // The prompt is there before the session and its level.
    terminal.wait_for("high").unwrap();
    terminal.type_text("/effort def").unwrap();
    terminal.wait_for_marked("default").unwrap();
    std::thread::sleep(std::time::Duration::from_millis(300));
    terminal.press(Key::Enter).unwrap();
    wait_for_words(
        &terminal,
        "New sessions think as long as their model does by itself. This one stays at high",
    );
    assert_eq!(mine(&stage), json!({"model": KIMI}));
    assert_eq!(leave(terminal), 0);
}

/// On a slow computer the prompt is there before the session, and its level isn't known yet. What is chosen then counts
/// all the same, and is said.
#[tokio::test(flavor = "multi_thread")]
async fn a_level_can_be_given_back_before_the_session_has_begun() {
    let stage = stage().await;
    put(&stage, "blinkcode/settings.json", &json!({"effort": "high", "model": "a/new"}));
    // Nobody knows this model yet, so the session waits for the list of models before it begins.
    stage.model.route("/api/v1/ai/models", Reply::json(json!({})).hangs_after(0));
    let terminal = begin(&stage, &[]);
    terminal.type_text("/effort def").unwrap();
    terminal.wait_for_marked("default").unwrap();
    std::thread::sleep(std::time::Duration::from_millis(300));
    terminal.press(Key::Enter).unwrap();
    wait_for_words(&terminal, "New sessions think as long as their model does by itself");
    assert_eq!(mine(&stage), json!({"model": "a/new"}));
    assert_eq!(leave(terminal), 0);
}
