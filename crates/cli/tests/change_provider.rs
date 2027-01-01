//! Another provider in the middle of a session: the real program and scripted providers.
#![allow(clippy::unwrap_used, reason = "a test that can't start its program should fail")]

mod support;

use std::{path::Path, sync::Arc};

use blinkcode_testkit::{
    FakeModel, Key, RecordedRequest, Reply, Terminal,
    look::{Marks as _, is_idle},
};
use serde_json::{Value, json};
use support::{person::*, *};
use tokio::sync::Barrier;

const OTHER_KEY: &str = "sk-of-the-other-0123456789";

fn settings(stage: &Stage, settings: &Value) {
    let folder = stage.home.path().join("blinkcode");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("settings.json"), settings.to_string()).unwrap();
}

fn asked(server: &FakeModel) -> Vec<RecordedRequest> {
    server.requests().into_iter().filter(|request| request.method == "POST").collect()
}

/// Thinks aloud, the way open models do.
fn thinks(thought: &str, answer: &str) -> Reply {
    Reply::chunks(vec![
        json!({"choices": [{"index": 0, "delta": {"reasoning": thought}}]}),
        json!({"choices": [{"index": 0, "delta": {"content": answer}, "finish_reason": "stop"}]}),
        json!({"choices": [], "usage": {"prompt_tokens": 100, "completion_tokens": 10}}),
    ])
}

/// OpenAI's own form, from a server that has GPT.
fn responses(text: &str) -> Reply {
    Reply::chunks(vec![
        json!({"type": "response.output_text.delta", "output_index": 0, "delta": text}),
        json!({"type": "response.completed", "response": {"status": "completed",
            "usage": {"input_tokens": 100, "output_tokens": 10}}}),
    ])
}

async fn other() -> FakeModel {
    let server = FakeModel::start([]).await.unwrap();
    server
        .route("/v1/models", Reply::json(json!({"data": [{"id": "gpt-6-luna", "context_length": 200_000}]})));
    server
}

/// Text that follows Enter at once is a paste, so the command has to be gone first.
fn choose(terminal: &Terminal, command: &str) {
    say(terminal, command);
    terminal.wait_until("the command to be taken", is_idle).unwrap();
}

fn ended(terminal: &Terminal) {
    terminal.wait_until("the turn to end", |screen| !screen.contains("esc stop")).unwrap();
}

/// F-0358, F-0382: from Blink to OpenAI and back in one session. The conversation goes along in the
/// form of each, thoughts stay with whom they belong to, each key goes to its own address, and the
/// tools for editing are those the model was made for.
#[tokio::test(flavor = "multi_thread")]
async fn a_session_goes_on_with_another_provider_and_comes_back() {
    let stage = Stage::new([thinks("a private thought", "The first answer.")]).await;
    let openai = other().await;
    openai.push(responses("The second answer."));
    stage.model.push(Reply::text("The third answer."));
    settings(&stage, &json!({"providers": {"openai": {"baseUrl": format!("{}/v1", openai.url())}}}));
    let glm = "zai/glm-5.4";
    stage.has_models(&[(glm, 200_000)]);
    let terminal = open(&stage, &["--model", glm], &[("OPENAI_API_KEY", OTHER_KEY)]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    say(&terminal, "first question");
    terminal.wait_for("The first answer.").unwrap();
    ended(&terminal);

    choose(&terminal, "/model openai:gpt-6-luna");
    // Said at once: it waits until the new provider is ready.
    say(&terminal, "second question");
    terminal.wait_for("The second answer.").unwrap();
    ended(&terminal);
    assert!(terminal.screen().contains("gpt-6-luna"), "{}", terminal.screen());
    // Whose account it is follows the model.
    say(&terminal, "/status");
    let is_told = |screen: &str| {
        screen.lines().any(|row| row.contains("Account") && row.contains("OpenAI, OPENAI_API_KEY"))
    };
    terminal.wait_until("the account of the new provider", is_told).unwrap();
    terminal.press(Key::Escape).unwrap();
    terminal.wait_until("the page to close", |screen| !screen.contains("Account")).unwrap();

    choose(&terminal, "/model zai/glm-5.4");
    say(&terminal, "third question");
    terminal.wait_for("The third answer.").unwrap();
    assert_eq!(leave(terminal), 0);

    let (blink, openai) = (asked(&stage.model), asked(&openai));
    assert_eq!((blink.len(), openai.len()), (2, 1));
    let second = &openai[0];
    assert!(second.path.ends_with("/responses"), "{}", second.path);
    assert_eq!(second.body["model"], "gpt-6-luna");
    let text = second.body.to_string();
    for part in ["first question", "The first answer.", "second question"] {
        assert!(text.contains(part), "{part} is missing: {text}");
    }
    assert!(!text.contains("a private thought"), "{text}");
    let third = blink[1].body.to_string();
    assert!(third.contains("The second answer.") && third.contains("a private thought"), "{third}");
    // Whose key went where.
    let key = |request: &RecordedRequest| request.header("authorization").unwrap().to_owned();
    assert_eq!(key(second), format!("Bearer {OTHER_KEY}"));
    assert!(blink.iter().all(|request| key(request) == format!("Bearer {KEY}")));
    let names = |request: &RecordedRequest| -> Vec<String> {
        let all = request.body["tools"].as_array().unwrap().iter();
        all.filter_map(|tool| tool["name"].as_str().or(tool["function"]["name"].as_str()))
            .map(str::to_owned)
            .collect()
    };
    let has = |request: &RecordedRequest, name: &str| names(request).iter().any(|tool| tool == name);
    assert!(has(second, "apply_patch") && !has(second, "Edit") && !has(second, "Write"));
    assert!(blink.iter().all(|request| has(request, "Edit") && !has(request, "apply_patch")));
}

/// 6P6: beside the model at the start stands who is paid for it, and not the plan that pays for others.
#[tokio::test(flavor = "multi_thread")]
async fn the_start_page_names_who_is_paid_for_this_model() {
    let stage = Stage::new([]).await;
    let openai = other().await;
    settings(&stage, &json!({"providers": {"openai": {"baseUrl": format!("{}/v1", openai.url())}}}));
    let terminal = open(&stage, ASKS, &[("OPENAI_API_KEY", OTHER_KEY)]);
    terminal.wait_for("model   Blink Pro").unwrap();
    say(&terminal, "/model openai:gpt-6-luna");
    let is_openai = |screen: &str| screen.contains("gpt-6-luna   OpenAI ") && !screen.contains("Blink Pro");
    terminal.wait_until("OpenAI beside its model", is_openai).unwrap();
    // The plan was heard of before, so it stands there again at once.
    say(&terminal, "/model blink:test/model");
    terminal.wait_for("model   Blink Pro").unwrap();
    assert_eq!(leave(terminal), 0);
}

/// 2F2: a session comes back to its model, also when that is one of another provider than the start has. Its provider is
/// made ready before anything is sent. Without its key it is said, once, and the model of the start answers.
#[tokio::test(flavor = "multi_thread")]
async fn a_session_comes_back_to_the_provider_it_was_with() {
    let stage = Stage::new([Reply::text("The first answer.")]).await;
    let openai = other().await;
    openai.push(responses("The second answer."));
    openai.push(responses("The third answer."));
    stage.model.push(Reply::text("The fourth answer."));
    let providers = json!({"providers": {"openai": {"baseUrl": format!("{}/v1", openai.url())}}});
    settings(&stage, &providers);
    let glm = "zai/glm-5.4";
    stage.has_models(&[(glm, 200_000)]);
    let key = [("OPENAI_API_KEY", OTHER_KEY)];
    let turn = |terminal: &Terminal, prompt: &str, answer: &str| {
        say(terminal, prompt);
        terminal.wait_for(answer).unwrap();
        ended(terminal);
    };
    let terminal = open(&stage, &["--model", glm], &key);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    turn(&terminal, "first question", "The first answer.");
    choose(&terminal, "/model openai:gpt-6-luna");
    turn(&terminal, "second question", "The second answer.");
    assert_eq!(leave(terminal), 0);

    // New sessions begin with another model by now.
    settings(&stage, &providers);
    let terminal = open(&stage, &["-c"], &key);
    terminal.wait_for("gpt-6-luna").unwrap();
    turn(&terminal, "third question", "The third answer.");
    assert_eq!(leave(terminal), 0);
    assert_eq!((asked(&stage.model).len(), asked(&openai).len()), (1, 2));

    let terminal = open(&stage, &["-c"], &[]);
    terminal.wait_for("Not openai:gpt-6-luna as before, but").unwrap();
    turn(&terminal, "fourth question", "The fourth answer.");
    assert_eq!(leave(terminal), 0);
    assert_eq!((asked(&stage.model).len(), asked(&openai).len()), (2, 2));
}

/// A provider that is set up while the session runs is there at the next `/model`, and so is a
/// change to it, without a restart.
#[tokio::test(flavor = "multi_thread")]
async fn a_provider_set_up_a_moment_ago_is_there() {
    let stage = Stage::new([]).await;
    let terminal = open(&stage, &[], &[]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    for answer in ["From the first place.", "From the second place."] {
        let acme = FakeModel::start([Reply::text(answer)]).await.unwrap();
        acme.route("/v1/models", Reply::json(json!({"data": [{"id": "org/coder"}]})));
        settings(&stage, &json!({"providers": {"acme": {"baseUrl": format!("{}/v1", acme.url())}}}));
        choose(&terminal, "/model acme:org/coder");
        say(&terminal, "go");
        terminal.wait_for(answer).unwrap();
        ended(&terminal);
        assert_eq!(asked(&acme)[0].body["model"], "org/coder");
    }
    assert_eq!(leave(terminal), 0);
}

/// Neither the new key nor the old one is in anything the session leaves behind, although the
/// model repeats both.
#[tokio::test(flavor = "multi_thread")]
async fn the_key_of_the_new_provider_is_hidden_as_well() {
    let stage = Stage::new([Reply::text("Hello.")]).await;
    let openai = other().await;
    openai.push(responses(&format!("Your key is {OTHER_KEY}, I think.")));
    settings(&stage, &json!({"providers": {"openai": {"baseUrl": format!("{}/v1", openai.url())}}}));
    let terminal = open(&stage, &[], &[("OPENAI_API_KEY", OTHER_KEY)]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    choose(&terminal, "/model openai:gpt-6-luna");
    say(&terminal, "go");
    terminal.wait_for("I think.").unwrap();
    assert!(!terminal.screen().contains(OTHER_KEY), "{}", terminal.screen());
    assert_eq!(leave(terminal), 0);
    let mut files = 0;
    look_through(stage.home.path(), &mut |file, text| {
        files += 1;
        assert!(!text.contains(OTHER_KEY), "{} has the key", file.display());
    });
    assert!(files > 0);
}

fn look_through(folder: &Path, look: &mut impl FnMut(&Path, &str)) {
    for entry in std::fs::read_dir(folder).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            look_through(&path, look);
        } else {
            look(&path, &String::from_utf8_lossy(&std::fs::read(&path).unwrap()));
        }
    }
}

/// Without a key, against the company's rules, or to a provider nobody knows: the model stays, the
/// person reads why, and no request is sent.
#[tokio::test(flavor = "multi_thread")]
async fn a_change_that_cannot_be_leaves_everything_as_it_was() {
    let stage = Stage::new([Reply::text("Still here.")]).await;
    let company = stage.home.path().join("company");
    std::fs::create_dir_all(&company).unwrap();
    let rules = json!({"policy": {"deniedModels": ["*luna*"]}});
    std::fs::write(company.join("managed.json"), rules.to_string()).unwrap();
    let openai = other().await;
    let place = format!("{}/v1", openai.url());
    settings(&stage, &json!({"providers": {"openai": {"baseUrl": place}, "zai": {"baseUrl": place}}}));
    let company = company.display().to_string();
    let env = [("OPENAI_API_KEY", OTHER_KEY), ("BLINKCODE_TEST_SYSTEM_FOLDER", company.as_str())];
    let terminal = open(&stage, &[], &env);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    choose(&terminal, "/model openai:gpt-6-luna");
    terminal.wait_for("The model stays as it was.").unwrap();
    terminal.wait_for("gpt-6-luna is refused by").unwrap();
    choose(&terminal, "/model zai:glm-5.4");
    terminal.wait_for("blinkcode login zai").unwrap();
    say(&terminal, "go");
    terminal.wait_for("Still here.").unwrap();
    assert_eq!(leave(terminal), 0);
    assert_eq!(asked(&stage.model)[0].body["model"], MODEL);
    assert!(asked(&openai).is_empty());
}

/// F-0373: the list behind `/model` has the models of every provider with a key, and those of a server
/// on this computer that nobody set up, each with its window and its price. One of them is chosen and
/// answers in the same session.
#[tokio::test(flavor = "multi_thread")]
async fn the_list_has_the_models_of_every_provider() {
    let stage = Stage::new([]).await;
    let openai = other().await;
    let ollama = FakeModel::start([Reply::text("From this computer.")]).await.unwrap();
    ollama.route("/v1/models", Reply::json(json!({"data": [{"id": "qwen4:30b", "context_length": 64_000}]})));
    settings(&stage, &json!({"providers": {"openai": {"baseUrl": format!("{}/v1", openai.url())}}}));
    let place = ollama.url().replace("http://", "");
    let env = [("OPENAI_API_KEY", OTHER_KEY), ("OLLAMA_HOST", place.as_str())];
    let terminal = open(&stage, &[], &env);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    terminal.type_text("/model o").unwrap();
    terminal.wait_for("openai:gpt-6-luna").unwrap();
    terminal.type_text("llama").unwrap();
    terminal.wait_for("64k context   on this computer").unwrap();
    terminal.press(Key::Enter).unwrap();
    wait_for_model(&terminal, "ollama:qwen4:30b");
    say(&terminal, "go");
    terminal.wait_for("From this computer.").unwrap();
    assert_eq!(asked(&ollama)[0].body["model"], "qwen4:30b");
    assert!(asked(&ollama)[0].header("authorization").is_none(), "no key of anybody");
    assert_eq!(leave(terminal), 0);
}

/// One provider that is slow holds up nobody else, and the page keeps its order when it answers. What is marked
/// stays marked, also when Blink failed and everybody is asked again.
#[tokio::test(flavor = "multi_thread")]
async fn a_slow_provider_holds_up_only_its_own_models() {
    let stage = Stage::new([]).await;
    stage.model.route("/api/v1/ai/models", Reply::error(503, json!("Later.")));
    let list = |names: &[&str]| {
        let row = |name: &&str| json!({"id": name, "context_length": 64_000});
        Reply::json(json!({"data": names.iter().map(row).collect::<Vec<_>>()}))
    };
    let (slow, quick) = (FakeModel::start([]).await.unwrap(), FakeModel::start([]).await.unwrap());
    let gate = Arc::new(Barrier::new(2));
    slow.route("/v1/models", list(&["heron-a"]).waits_at(&gate));
    quick.route("/v1/models", list(&["heron-b", "heron-c"]));
    let of = |server: &FakeModel| json!({"baseUrl": format!("{}/v1", server.url())});
    settings(&stage, &json!({"providers": {"first": of(&slow), "second": of(&quick)}}));
    let terminal = open(&stage, &[], &[]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    terminal.type_text("/model heron").unwrap();
    let screen = terminal.wait_for("second:heron-c").unwrap();
    assert!(!screen.contains("heron-a") && screen.contains("Loading models"), "{screen}");
    terminal.press(Key::Down).unwrap();
    terminal.wait_for_marked("second:heron-c").unwrap();

    gate.wait().await;
    let screen = terminal.wait_for("first:heron-a").unwrap();
    assert!(screen.marks("second:heron-c"), "{screen}");
    assert!(screen.find("first:heron-a") < screen.find("second:heron-b"), "{screen}");

    // Blink's list didn't come, so all are asked once more, and the first one is slow again.
    let row = json!({"id": "test/heron-d", "context_window": 64_000, "supported_parameters": ["tools"]});
    stage.model.route("/api/v1/ai/models", Reply::json(json!({"data": [row]})));
    let asked = |server: &FakeModel| server.requests().iter().filter(|one| one.path == "/v1/models").count();
    let before = asked(&quick);
    let has_all = |screen: &str| screen.contains("first:heron-a") && screen.marks("second:heron-c");
    terminal.wait_until("the second round", |_| asked(&quick) > before && asked(&slow) > 1).unwrap();
    assert!(has_all(&terminal.screen()), "nothing goes away meanwhile: {}", terminal.screen());
    gate.wait().await;
    let screen = terminal.wait_for("test/heron-d").unwrap();
    assert!(has_all(&screen), "{screen}");
    drop(terminal);
}

/// F-0368: `modelPicker` says which models the list has, and in which order. One that no provider lists
/// is there with the window and the price of the settings, and goes out as it was written.
#[tokio::test(flavor = "multi_thread")]
async fn the_list_has_what_the_person_picked() {
    let stage = Stage::new([Reply::text("Mine.")]).await;
    let row = |id: &str| json!({"id": id, "context_window": 1_000_000, "supported_parameters": ["tools"]});
    let listed = json!({"data": [row("test/first"), row("test/second"), row("test/unwanted")]});
    stage.model.route("/api/v1/ai/models", Reply::json(listed));
    let openai = other().await;
    settings(
        &stage,
        &json!({
            "modelPicker": ["test/second", "Lab/Special_1", "openai:gpt-6-luna", "test/first"],
            "models": {"Lab/Special_1": {"contextWindow": 96_000, "price": {"input": 3.0, "output": 9.0}}},
            "providers": {"openai": {"baseUrl": format!("{}/v1", openai.url())}},
        }),
    );
    let terminal = open(&stage, &[], &[("OPENAI_API_KEY", OTHER_KEY)]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    terminal.type_text("/model ").unwrap();
    terminal.wait_for("openai:gpt-6-luna").unwrap();
    // Any of the providers may be the last one to answer.
    let screen = terminal.wait_until("all of them", |screen| !screen.contains("Loading models")).unwrap();
    let place = |name: &str| screen.find(name).unwrap_or_else(|| panic!("{name} is missing: {screen}"));
    let places = ["test/second", "Lab/Special_1", "openai:gpt-6-luna", "test/first"].map(place);
    assert!(places.is_sorted(), "{screen}");
    let special = screen.lines().find(|line| line.contains("Lab/Special_1")).unwrap();
    assert!(special.contains("$3.00") && special.contains("$9.00"), "{special}");
    for unwanted in ["test/unwanted", "deepseek", "kimi"] {
        assert!(!screen.contains(unwanted), "{unwanted}: {screen}");
    }
    terminal.type_text("Lab").unwrap();
    terminal.wait_until("one row", |screen| !screen.contains("test/first")).unwrap();
    terminal.wait_for("96k context").unwrap();
    terminal.press(Key::Enter).unwrap();
    wait_for_model(&terminal, "Special_1");
    say(&terminal, "go");
    terminal.wait_for("Mine.").unwrap();
    assert_eq!(asked(&stage.model)[0].body["model"], "Lab/Special_1");
    assert_eq!(leave(terminal), 0);
}

/// F-0378: while `zeroRetention` is on, the list says what a gateway does and what it doesn't, and has no
/// model that would be refused. Under a company's rule that is every model of the gateway.
#[tokio::test(flavor = "multi_thread")]
async fn the_list_says_that_a_gateway_itself_is_not_covered() {
    let stage = Stage::new([]).await;
    let row = |id: &str, kept: &str| json!({"id": id, "context_window": 1_000_000, "zdr": kept, "supported_parameters": ["tools"]});
    let listed = json!({"data": [row("test/asked", "some"), row("test/keeps", "none")]});
    stage.model.route("/api/v1/ai/models", Reply::json(listed));
    settings(&stage, &json!({"zeroRetention": true}));
    let terminal = open(&stage, &[], &[]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    terminal.type_text("/model test").unwrap();
    terminal.wait_for("1M context   the gateway itself isn't covered").unwrap();
    assert!(!terminal.screen().contains("test/keeps"), "{}", terminal.screen());
    drop(terminal);

    let company = stage.home.path().join("company");
    std::fs::create_dir_all(&company).unwrap();
    std::fs::write(company.join("managed.json"), r#"{"policy": {"zeroDataRetentionOnly": true}}"#).unwrap();
    let here = FakeModel::start([]).await.unwrap();
    here.route("/v1/models", Reply::json(json!({"data": [{"id": "small", "context_length": 64_000}]})));
    settings(&stage, &json!({"providers": {"here": {"baseUrl": format!("{}/v1", here.url())}}}));
    let company = company.display().to_string();
    let env = [("BLINKCODE_TEST_SYSTEM_FOLDER", company.as_str())];
    let terminal = open(&stage, &["--model", "here:small"], &env);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    terminal.type_text("/model ").unwrap();
    terminal.wait_for("64k context").unwrap();
    assert!(!terminal.screen().contains("test/asked"), "{}", terminal.screen());
    assert_eq!(leave(terminal), 0);
}

/// F-0395: another model has read nothing yet, and one line says what that costs before anything is
/// sent, in what pays for it (4P14). A short talk is not worth one.
#[tokio::test(flavor = "multi_thread")]
async fn a_change_says_what_reading_everything_again_costs() {
    let long = |answer: &str| {
        Reply::chunks(vec![
            json!({"choices": [{"index": 0, "delta": {"content": answer}, "finish_reason": "stop"}]}),
            json!({"choices": [], "usage": {"prompt_tokens": 60_000, "completion_tokens": 10}}),
        ])
    };
    for (balance, credits, costs) in [(50, 0, "$0.12"), (0, 500, "1.6 credits")] {
        let stage = Stage::new([Reply::text("Short."), long("Long.")]).await;
        let left = json!({"data": {"remaining": balance, "plan_credits": credits}});
        stage.model.route("/api/v1/ai/credits", Reply::json(left));
        let price = json!({"input": 2.0, "output": 4.0});
        settings(
            &stage,
            &json!({"models": {"test/other": {"price": price}, "test/third": {"price": price}}}),
        );
        let terminal = open(&stage, &[], &[]);
        terminal.wait_until("an empty prompt", is_idle).unwrap();
        say(&terminal, "one");
        terminal.wait_for("Short.").unwrap();
        ended(&terminal);
        choose(&terminal, "/model test/other");
        wait_for_model(&terminal, "other");
        say(&terminal, "two");
        terminal.wait_for("Long.").unwrap();
        ended(&terminal);
        assert!(!terminal.screen().contains("reads the whole"), "{}", terminal.screen());
        choose(&terminal, "/model test/third");
        wait_for_words(&terminal, &format!("about 60k tokens. That costs about {costs}."));
        assert_eq!(asked(&stage.model).len(), 2, "said before anything is sent");
        terminal.press(Key::Escape).unwrap();
        assert_eq!(leave(terminal), 0);
    }
}

/// Without a screen the same command does the same.
#[tokio::test]
async fn a_program_changes_the_provider_too() {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let stage = Stage::new([Reply::text("One.")]).await;
    let openai = other().await;
    openai.push(responses("Two."));
    settings(&stage, &json!({"providers": {"openai": {"baseUrl": format!("{}/v1", openai.url())}}}));
    let mut command =
        stage.command(&["-p", "--input-format", "stream-json", "--output-format", "stream-json"]);
    command.env("OPENAI_API_KEY", OTHER_KEY).stdin(std::process::Stdio::piped());
    let mut child = command.spawn().unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let prompt = |text: &str| json!({"type": "prompt", "parts": [{"type": "text", "text": text}]});
    let said = [prompt("one"), json!({"type": "set_model", "model": "openai:gpt-6-luna"}), prompt("two")];
    let mut said = said.iter();
    stdin.write_all(format!("{}\n", said.next().unwrap()).as_bytes()).await.unwrap();
    let mut turns = 0;
    while let Some(line) = lines.next_line().await.unwrap() {
        let line: Value = serde_json::from_str(&line).unwrap();
        if line["type"] == "turn_finished" {
            turns += 1;
            if turns == 2 {
                break;
            }
            for command in said.by_ref() {
                stdin.write_all(format!("{command}\n").as_bytes()).await.unwrap();
            }
        }
    }
    drop(stdin);
    while lines.next_line().await.unwrap().is_some() {}
    assert!(child.wait().await.unwrap().success());
    assert_eq!((asked(&stage.model).len(), asked(&openai).len()), (1, 1));
}

/// What `acme` answers in its order: its list first, whenever that is asked for. It wants a key, or it would be a
/// server of one's own, where nothing costs anything.
async fn acme(stage: &Stage, replies: impl IntoIterator<Item = Reply>) -> FakeModel {
    let acme = FakeModel::start(replies).await.unwrap();
    let place = json!({"baseUrl": format!("{}/v1", acme.url()), "apiKeyEnv": "ACME_KEY"});
    settings(stage, &json!({"providers": {"acme": place}}));
    acme
}

async fn with_key(stage: &Stage, args: &[&str], stdin: Option<&str>) -> Ended {
    let mut command = stage.command(args);
    command.env("ACME_KEY", OTHER_KEY);
    stage.end(command, stdin).await
}

/// The list of `acme`, whose one model costs this for a million tokens read and written.
fn list(price: Option<(f64, f64)>) -> Reply {
    let mut row = json!({"id": "org/coder", "context_length": 200_000, "top_provider": {"max_completion_tokens": 8_000}});
    if let Some((read, written)) = price {
        row["pricing"] =
            json!({"prompt": format!("{}", read / 1e6), "completion": format!("{}", written / 1e6)});
    }
    Reply::json(json!({"data": [row]}))
}

const BUDGET: [&str; 6] = ["-p", "go", "--output-format", "json", "--max-budget-usd", "1"];

/// A limit in dollars counts with the price of the provider that has the model, and that is asked for when nobody
/// knows it.
#[tokio::test]
async fn a_budget_has_the_price_of_the_other_provider() {
    let run = async |price, answers: &[&str]| {
        let stage = Stage::new([]).await;
        let replies = std::iter::once(list(price)).chain(answers.iter().map(|text| Reply::text(text)));
        let acme = acme(&stage, replies).await;
        let ended = with_key(&stage, &[&BUDGET[..], &["--model", "acme:org/coder"]].concat(), None).await;
        (ended.code, ended.result(), asked(&acme).len(), asked(&stage.model).len())
    };
    let (code, result, sent, _) = run(Some((1.0, 5.0)), &["Here."]).await;
    assert_eq!((code, &result["result"], sent), (Some(0), &json!("Here."), 1), "{result}");
    assert!(result["total_cost_usd"].as_f64().is_some_and(|usd| usd > 0.0), "{result}");

    // One answer would cost more than the limit.
    let (code, result, sent, _) = run(Some((500.0, 5_000.0)), &["Never."]).await;
    assert_eq!((code, &result["reason"], sent), (Some(6), &json!("budget_limit"), 0), "{result}");

    // Without a price nothing goes out, and the reason says what to do.
    let (code, result, sent, to_blink) = run(None, &["Never."]).await;
    assert_eq!(
        (code, &result["reason"], sent, to_blink),
        (Some(6), &json!("budget_limit"), 0, 0),
        "{result}"
    );
    let told = result.to_string();
    assert!(told.contains("no known price") && told.contains("`models`"), "{told}");
}

/// The same after a change in the session. The list didn't come with the change, so it is asked for once more, and
/// that at the new provider.
#[tokio::test]
async fn a_budget_looks_for_the_price_where_the_model_is_now() {
    let down = || Reply::error(503, json!({"error": {"message": "Later."}}));
    for (price, texts) in [(Some((1.0, 5.0)), 1), (None, 0)] {
        let stage = Stage::new([]).await;
        let acme = acme(&stage, [down(), list(price), Reply::text("From acme.")]).await;
        let args = [
            "-p",
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
            "--max-budget-usd",
            "1",
        ];
        let change = json!({"type": "set_model", "model": "acme:org/coder"});
        let prompt = json!({"type": "prompt", "parts": [{"type": "text", "text": "go"}]});
        let ended = with_key(&stage, &args, Some(&format!("{change}\n{prompt}\n"))).await;
        assert_eq!(asked(&acme).len(), texts, "{price:?}: {}", ended.stdout);
        assert!(asked(&stage.model).is_empty(), "{}", ended.stdout);
        assert_eq!(ended.stdout.contains("no known price"), price.is_none(), "{}", ended.stdout);
    }
}

/// A model without a price doesn't stand in while there is a limit in dollars. What it costs would be a secret.
#[tokio::test]
async fn nobody_without_a_price_stands_in_for_a_budget() {
    let gone =
        || Reply::error(404, json!({"error": {"message": "No such model", "code": "model_not_found"}}));
    // The limit of a goal is there only after the stand-ins were chosen.
    let goal = ["-p", "/goal square the circle"];
    for (args, has_limit) in [(&BUDGET[..], true), (&goal[..], true), (&["-p", "go"][..], false)] {
        for price in [Some((1.0, 5.0)), None] {
            let stage = Stage::new([gone()]).await;
            let replies = [Reply::text("Nobody can.\nGOAL: impossible"), Reply::text("More.")];
            let acme = acme(&stage, replies).await;
            acme.route("/v1/models", list(price));
            let ended =
                with_key(&stage, &[args, &["--fallback-model", "acme:org/coder"]].concat(), None).await;
            let (is_refused, told) = (has_limit && price.is_none(), ended.stdout.clone() + &ended.stderr);
            assert_eq!(asked(&acme).is_empty(), is_refused, "{args:?}, {price:?}: {told}");
            assert_eq!(told.contains("acme:org/coder can't stand in"), is_refused, "{args:?}: {told}");
        }
    }
}

fn gone() -> Reply {
    Reply::error(404, json!({"error": {"message": "No such model", "code": "model_not_found"}}))
}

/// The money is set aside at the price of whoever answers. One that is too dear is left out, and one that is only
/// dearer gets as long an answer as is paid for.
#[tokio::test]
async fn a_dearer_stand_in_keeps_the_limit_too() {
    let args = [
        "-p",
        "go",
        "--output-format",
        "json",
        "--max-budget-usd",
        "0.2",
        "--fallback-model",
        "acme:org/coder",
    ];
    for (price, is_paid) in [((5.0, 25.0), true), ((500.0, 5_000.0), false)] {
        let stage = Stage::new([gone()]).await;
        let acme = acme(&stage, [list(Some(price)), Reply::text("From acme.")]).await;
        let ended = with_key(&stage, &args, None).await;
        let sent = asked(&acme);
        assert_eq!(sent.len(), usize::from(is_paid), "{price:?}: {}", ended.stdout);
        if let Some(sent) = sent.first() {
            let body = &sent.body;
            let most = body["max_tokens"].as_u64().or(body["max_completion_tokens"].as_u64()).unwrap();
            assert!((2_000..8_000).contains(&most), "8,000 would cost all of it: {most}");
        } else {
            let told = ended.stdout;
            assert!(told.contains("acme:org/coder can't stand in. The limit of $0.20 is reached"), "{told}");
        }
    }
}

/// When the limit pays for no other answer of the stand-in, the one that was asked for gets another chance.
#[tokio::test]
async fn the_first_model_goes_on_when_the_stand_in_is_too_dear() {
    let stage = Stage::new([gone(), Reply::text("Back.")]).await;
    let price = json!({"input": 0.1, "output": 0.5});
    let path = stage.write("a.txt", "one\n");
    let arguments = json!({"file_path": path}).to_string();
    let call = json!({"index": 0, "id": "c1", "function": {"name": "Read", "arguments": arguments}});
    let reads = Reply::chunks(vec![
        json!({"choices": [{"index": 0, "delta": {"tool_calls": [call]}, "finish_reason": "tool_calls"}]}),
        json!({"choices": [], "usage": {"prompt_tokens": 35_000, "completion_tokens": 10}}),
    ]);
    let acme = FakeModel::start([list(Some((5.0, 25.0))), reads]).await.unwrap();
    let place = json!({"baseUrl": format!("{}/v1", acme.url()), "apiKeyEnv": "ACME_KEY"});
    settings(&stage, &json!({"providers": {"acme": place}, "models": {MODEL: {"price": price}}}));
    let args = ["-p", "go", "--max-budget-usd", "0.2", "--fallback-model", "acme:org/coder"];
    let ended = with_key(&stage, &args, None).await;
    assert_eq!(ended.stdout, "Back.\n", "{}", ended.stderr);
    assert_eq!((asked(&acme).len(), asked(&stage.model).len()), (1, 2), "{}", ended.stderr);
}

/// Three that are slow cost the time of one: none of these lists comes before all three were asked for.
#[tokio::test]
async fn all_stand_ins_are_asked_for_their_prices_at_once() {
    let stage = Stage::new([gone()]).await;
    let gate = Arc::new(Barrier::new(3));
    let (mut servers, mut providers) = (Vec::new(), json!({}));
    for (name, price) in [("a", None), ("b", None), ("c", Some((1.0, 5.0)))] {
        let server = FakeModel::start([Reply::text("From the last one.")]).await.unwrap();
        server.route("/v1/models", list(price).waits_at(&gate));
        providers[name] = json!({"baseUrl": format!("{}/v1", server.url()), "apiKeyEnv": "ACME_KEY"});
        servers.push(server);
    }
    settings(&stage, &json!({"providers": providers}));
    let others = "a:org/coder,b:org/coder,c:org/coder";
    let ended = with_key(&stage, &[&BUDGET[..], &["--fallback-model", others]].concat(), None).await;
    let sent: Vec<usize> = servers.iter().map(|server| asked(server).len()).collect();
    assert_eq!(sent, [0, 0, 1], "{} {}", ended.stdout, ended.stderr);
}

/// The session file says when a call got what, and under which id the provider knows it, and `/status`
/// says it of the last one.
#[tokio::test(flavor = "multi_thread")]
async fn a_slow_answer_can_be_explained_later() {
    // As long as those of the gateway, and another one that no honest server writes.
    let (id, odd) = ("gen-01KDVY7Q2M8ZC4R6T9WB3XNPHJ", "x".repeat(5_000));
    let answer = |id: &str, text: &str| {
        Reply::chunks(vec![
            json!({"id": id, "choices": [{"index": 0, "delta": {"content": text}, "finish_reason": "stop"}]}),
        ])
    };
    let stage = Stage::new([answer(&odd, "First."), answer(id, "Here I am.")]).await;
    let terminal = open(&stage, &[], &[]);
    terminal.resize(30, 80).unwrap();
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    say(&terminal, "hi");
    terminal.wait_for("First.").unwrap();
    ended(&terminal);
    say(&terminal, "hello");
    terminal.wait_for("Here I am.").unwrap();
    ended(&terminal);
    say(&terminal, "/status");
    terminal.wait_for("This session").unwrap();
    terminal.type_text("d").unwrap();
    terminal.wait_for("Last answer").unwrap();
    terminal.wait_for(id).unwrap();
    terminal.press(Key::Escape).unwrap();
    assert_eq!(leave(terminal), 0);

    let lines: Vec<Value> = files_below(stage.home.path())
        .iter()
        .filter(|file| file.extension().is_some_and(|kind| kind == "jsonl"))
        .flat_map(|file| {
            std::fs::read_to_string(file).unwrap().lines().map(str::to_owned).collect::<Vec<_>>()
        })
        .map(|line| serde_json::from_str(&line).unwrap())
        .collect();
    let mut all = lines.iter().filter(|line| line["type"] == "call_timed");
    let (first, timed) = (all.next().unwrap(), all.next().unwrap());
    assert_eq!(first["id"].as_str().unwrap().len(), 200, "{first}");
    assert_eq!(timed["id"], id, "{timed}");
    let ms = |name: &str| timed[name].as_u64().unwrap();
    assert!(ms("first_byte_ms") <= ms("first_token_ms"), "{timed}");
    assert!(ms("first_token_ms") <= ms("duration_ms"), "{timed}");
}

fn files_below(folder: &Path) -> Vec<std::path::PathBuf> {
    let paths = std::fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().path());
    paths.flat_map(|path| if path.is_dir() { files_below(&path) } else { vec![path] }).collect()
}

/// 5A5: a provider of the person's own has the name they gave it, and a key that nobody asks for is said in words.
#[tokio::test(flavor = "multi_thread")]
async fn an_own_provider_has_its_name_on_the_pages() {
    let stage = Stage::new([]).await;
    stage.model.route("/v1/models", Reply::json(json!({"data": [{"id": "big"}]})));
    let place =
        json!({"name": "At work", "baseUrl": format!("{}/v1", stage.model.url()), "protocol": "chat"});
    settings(&stage, &json!({"providers": {"work": place}}));
    let terminal = open(&stage, &["--model", "work:big"], &[]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    for page in ["/status", "/usage"] {
        say(&terminal, page);
        terminal.wait_for("At work, needs no key").unwrap();
        terminal.press(Key::Escape).unwrap();
        terminal.wait_until("an empty prompt", is_idle).unwrap();
    }
    assert_eq!(leave(terminal), 0);
}
