//! Money that is counted twice or not at all, answers that break, and servers that are odd: the
//! real program and scripted servers.
#![allow(clippy::unwrap_used, reason = "a test that can't start its program should fail")]

mod support;

use blinkcode_testkit::{FakeModel, Key, Reply, look::is_idle};
use serde_json::{Value, json};
use support::{person::*, *};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

const STREAM: [&str; 2] = ["--output-format", "stream-json"];

/// 4P13: nobody answered, and the person ends the waiting. Their words stand in the line, and the model gets them once.
#[tokio::test(flavor = "multi_thread")]
async fn whoever_ends_the_waiting_can_send_it_again() {
    let busy = Reply::error(503, json!({"error": {"message": "Busy"}})).with_header("retry-after", "30");
    let stage = Stage::new([busy]).await;
    let terminal = open(&stage, &[], &[]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    say(&terminal, "Count the plums");
    terminal.wait_for("Trying again in").unwrap();
    terminal.press(Key::Escape).unwrap();
    terminal.wait_for("Press Enter to send your message again.").unwrap();
    let screen = terminal.screen();
    assert_eq!(screen.matches("Count the plums").count(), 2, "above and in the line: {screen}");
    stage.model.push(Reply::text("There are 12."));
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("There are 12.").unwrap();
    assert_eq!(stage.asked().last().unwrap().to_string().matches("Count the plums").count(), 1);
    assert_eq!(leave(terminal), 0);
}

/// Thinks, says something, and reads this file three times over.
fn five_parts(path: &str, usage: Value) -> Reply {
    let piece = |delta: Value, reason: Value| json!({"id": "x", "choices": [{"index": 0, "delta": delta, "finish_reason": reason}], "usage": usage});
    let call = |index: usize| {
        let arguments = json!({"file_path": path, "offset": index + 1, "limit": 1}).to_string();
        let function = json!({"name": "Read", "arguments": arguments});
        piece(
            json!({"tool_calls": [{"index": index, "id": format!("c{index}"), "function": function}]}),
            Value::Null,
        )
    };
    Reply::chunks(vec![
        piece(json!({"reasoning": "Three lines."}), Value::Null),
        piece(json!({"content": "I read them."}), Value::Null),
        call(0),
        call(1),
        call(2),
        piece(json!({}), json!("tool_calls")),
    ])
}

fn tokens(result: &Value) -> (u64, u64) {
    let usage = &result["usage"];
    (usage["input_tokens"].as_u64().unwrap(), usage["output_tokens"].as_u64().unwrap())
}

/// MODEL-186: an answer of five parts, each with the count of the whole, counts once. That holds
/// for the answer as it comes, and for the session file when somebody goes on with it.
#[tokio::test]
async fn an_answer_of_many_parts_is_paid_for_once() {
    let stage = Stage::new([]).await;
    let path = stage.write("three.txt", "one\ntwo\nthree\n");
    let usage = json!({"prompt_tokens": 40_000, "completion_tokens": 700, "cost": 0.25});
    stage.model.push(five_parts(path.to_str().unwrap(), usage));
    stage.model.push(Reply::text("Read."));
    let json = ["--output-format", "json"];
    let first = stage.run(&[&["-p", "go", "--session-id", "once"], &json[..]].concat()).await;
    assert_eq!(first.code, Some(0), "{}", first.stderr);
    let first = first.result();
    // The second answer has 100 and 10.
    assert_eq!(tokens(&first), (40_100, 710));
    let price = 100.0 / 1e6 + 10.0 * 5.0 / 1e6;
    let usd = |result: &Value| result["total_cost_usd"].as_f64().unwrap();
    assert!((usd(&first) - 0.25 - price).abs() < 1e-9, "{first}");

    // What was spent before counts for the limit, and it counts once.
    stage.model.push(Reply::text("More."));
    let more = ["-p", "more", "--resume", "once", "--max-budget-usd"];
    let again = stage.run(&[&more[..], &["0.3"], &json[..]].concat()).await;
    assert_eq!(again.code, Some(0), "{}", again.stdout);
    let refused = stage.run(&[&more[..], &["0.2"], &json[..]].concat()).await;
    assert_ne!(refused.code, Some(0), "0.25 were spent before: {}", refused.stdout);
}

/// MODEL-184: the server counts nothing, or says zero. The program guesses, says that the price is
/// its own estimate, and makes room before the window is full.
#[tokio::test]
async fn a_server_that_counts_nothing_does_not_hide_a_full_window() {
    for usage in [Value::Null, json!({"prompt_tokens": 0, "completion_tokens": 0})] {
        let stage = Stage::new([]).await;
        let text = "All of these words are read by the model again and again.\n".repeat(400);
        let folder = stage.home.path().join("blinkcode");
        std::fs::create_dir_all(&folder).unwrap();
        let settings = json!({"models": {MODEL: {"contextWindow": 30_000, "maxOutputTokens": 2_000}}});
        std::fs::write(folder.join("settings.json"), settings.to_string()).unwrap();
        for step in 0..8 {
            let path = stage.write(&format!("long{step}.txt"), &format!("{step}\n{text}"));
            let arguments = json!({"file_path": path}).to_string();
            let call = json!({"index": 0, "id": format!("c{step}"), "function": {"name": "Read", "arguments": arguments}});
            let delta = |delta: Value, reason: Value| json!({"choices": [{"index": 0, "delta": delta, "finish_reason": reason}], "usage": usage});
            stage.model.push(Reply::chunks(vec![
                delta(json!({"tool_calls": [call]}), Value::Null),
                delta(json!({}), json!("tool_calls")),
            ]));
        }
        stage.model.answer_to(
            "replaced by a summary that you write now",
            Reply::text("Eight files were read, one after the other."),
        );
        stage.model.push(Reply::text("Done."));
        let ended = stage.run(&[&["-p", "read all"], &STREAM[..]].concat()).await;
        assert_eq!(ended.code, Some(0), "{usage}: {}", ended.stderr);
        let lines = ended.lines();
        let mut counted: Vec<&Value> = lines.iter().filter(|line| line["type"] == "usage_updated").collect();
        // The last answer comes with its count.
        counted.pop();
        assert!(counted.iter().all(|line| line["usage"]["input"].as_u64() > Some(500)), "{counted:?}");
        assert!(counted.iter().all(|line| line["cost"]["reported"] == false), "{counted:?}");
        assert!(counted.iter().all(|line| line["cost"]["usd"].as_f64() > Some(0.0005)), "{counted:?}");
        let sizes: Vec<usize> = stage.asked().iter().map(|request| request.to_string().len()).collect();
        // Four characters are about a token, and the window has 30,000 of them.
        assert!(sizes.iter().all(|size| *size < 4 * 30_000 + 60_000), "{usage}: {sizes:?}");
        assert!(
            lines.iter().any(|line| line["type"] == "compacted" || line["type"] == "results_cleared")
                || sizes.windows(2).any(|pair| pair[1] < pair[0]),
            "{usage}: {sizes:?}"
        );
    }
}

/// MODEL-179: the server fails twice on calls its own model wrote. The model is told both times,
/// so no request is the same as the one before.
#[tokio::test]
async fn an_unreadable_call_is_told_to_the_model_and_not_sent_ten_times() {
    let failed = || {
        let said = "error parsing tool call: raw='{\"cmd\": \"ls', err=unexpected end of JSON input";
        Reply::error(500, json!({"error": {"message": said}}))
    };
    let stage = Stage::new([failed(), failed(), Reply::text("Now it works.")]).await;
    let ended = stage.run(&["-p", "go"]).await;
    assert_eq!((ended.code, ended.stdout.trim()), (Some(0), "Now it works."), "{}", ended.stderr);
    let asked = stage.asked();
    assert_eq!(asked.len(), 3);
    assert!(asked.windows(2).all(|pair| pair[0] != pair[1]));
    assert!(last_text(&asked[1]).contains("nothing was run"), "{}", last_text(&asked[1]));
}

/// MODEL-053: the program stands still while the server hangs up, as when a laptop is closed.
/// Afterwards it notices, asks again and ends the task.
#[tokio::test]
#[cfg(unix)]
async fn an_answer_that_died_while_the_program_slept_is_asked_for_again() {
    use tokio::io::{AsyncBufReadExt, BufReader};
    let half =
        Reply::text("one two three four").cut_after(3).with_pause(std::time::Duration::from_millis(300));
    let stage = Stage::new([half, Reply::text("All of it.")]).await;
    let args = [&["-p", "go", "--include-partial-messages"], &STREAM[..]].concat();
    let mut child = stage.command(&args).spawn().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    while !lines.next_line().await.unwrap().unwrap().contains("text_delta") {}
    let signal = |name: &str| {
        let id = child.id().unwrap().to_string();
        assert!(std::process::Command::new("kill").args([name, &id]).status().unwrap().success());
    };
    signal("-STOP");
    // The server needs less than one second for the rest, and then hangs up.
    tokio::time::sleep(std::time::Duration::from_secs(2)).await;
    signal("-CONT");
    let mut rest = Vec::new();
    while let Some(line) = lines.next_line().await.unwrap() {
        rest.push(serde_json::from_str::<Value>(&line).unwrap());
    }
    assert!(rest.iter().any(|line| line["type"] == "retrying"), "{rest:?}");
    assert_eq!(rest.last().unwrap()["result"], "All of it.");
}

/// F-0387: the server hangs in the middle of its answer. After the limit it is asked again, and
/// the words that came before are not there twice.
#[tokio::test]
async fn an_answer_that_hangs_is_asked_for_again_without_doubling_its_words() {
    let hangs = Reply::text("The word is heron and nothing else").hangs_after(3);
    let stage = Stage::new([]).await;
    let server =
        blinkcode_testkit::FakeModel::start([hangs, Reply::text("The word is heron.")]).await.unwrap();
    server.route("/v1/models", Reply::json(json!({"data": []})));
    let folder = stage.home.path().join("blinkcode");
    std::fs::create_dir_all(&folder).unwrap();
    let own = json!({"baseUrl": format!("{}/v1", server.url()), "idleTimeoutMs": 1_000});
    std::fs::write(folder.join("settings.json"), json!({"providers": {"mine": own}}).to_string()).unwrap();
    let args = ["-p", "go", "--model", "mine:small", "--session-id", "hangs"];
    let ended = stage.run(&[&args[..], &STREAM[..]].concat()).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    assert_eq!(ended.result()["result"], "The word is heron.");
    let lines = ended.lines();
    assert_eq!(lines.iter().filter(|line| line["type"] == "retrying").count(), 1);
    let answers: Vec<&Value> = lines
        .iter()
        .filter(|line| line["type"] == "message_added" && line["message"]["role"] == "assistant")
        .collect();
    assert_eq!(answers.len(), 1, "{answers:?}");
    // Nor does the model read them twice, now or later.
    server.push(Reply::text("Yes."));
    let again = stage.run(&["-p", "sure?", "--model", "mine:small", "--resume", "hangs"]).await;
    assert_eq!(again.code, Some(0), "{}", again.stderr);
    // The list of models is asked for on the side, and can come last.
    let requests = server.requests();
    let last = requests.iter().rfind(|request| request.path.ends_with("/chat/completions"));
    let last = last.unwrap().body.to_string();
    assert_eq!(last.matches("The word is").count(), 1, "{last}");
}

/// Headers from a command of the person: the command doesn't see our own key, and what it prints is
/// hidden like any key, although it came long after the session began.
#[tokio::test]
#[cfg(unix)]
async fn headers_of_a_command_are_secret_and_it_sees_none_of_ours() {
    const TOKEN: &str = "token-from-a-command-77";
    let stage = Stage::new([]).await;
    let server =
        blinkcode_testkit::FakeModel::start([Reply::text(&format!("I saw {TOKEN} there."))]).await.unwrap();
    server.route("/v1/models", Reply::json(json!({"data": []})));
    let seen = stage.home.path().join("seen");
    let line = format!("env > '{}'; echo '{{\"X-Token\": \"{TOKEN}\"}}'", seen.display());
    let folder = stage.home.path().join("blinkcode");
    std::fs::create_dir_all(&folder).unwrap();
    let own = json!({"baseUrl": format!("{}/v1", server.url()), "headersHelper": line});
    std::fs::write(folder.join("settings.json"), json!({"providers": {"mine": own}}).to_string()).unwrap();
    let ended = stage.run(&["-p", "go", "--model", "mine:small"]).await;
    assert_eq!((ended.code, ended.stdout.trim()), (Some(0), "I saw [hidden] there."), "{}", ended.stderr);
    assert_eq!(server.requests().last().unwrap().header("x-token"), Some(TOKEN));
    let environment = std::fs::read_to_string(seen).unwrap();
    assert!(environment.contains("HOME=") && !environment.contains("BLINK_API_KEY"), "{environment}");
}

/// MODEL-034: how long an answer may be silent is a setting of its provider.
#[tokio::test]
async fn settings_of_a_provider_reach_its_requests() {
    let stage = Stage::new([]).await;
    let server = blinkcode_testkit::FakeModel::start([
        // Nothing comes for longer than this provider may be silent.
        Reply::text("late words").with_pause(std::time::Duration::from_secs(4)),
        Reply::text("In time."),
    ])
    .await
    .unwrap();
    server.route("/v1/models", Reply::json(json!({"data": []})));
    let folder = stage.home.path().join("blinkcode");
    std::fs::create_dir_all(&folder).unwrap();
    let own = json!({"baseUrl": format!("{}/v1", server.url()), "parallel": 1, "idleTimeoutMs": 1_000});
    std::fs::write(folder.join("settings.json"), json!({"providers": {"mine": own}}).to_string()).unwrap();
    let ended = stage.run(&[&["-p", "go", "--model", "mine:small"], &STREAM[..]].concat()).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    let lines = ended.lines();
    let retry = lines.iter().find(|line| line["type"] == "retrying").unwrap();
    assert!(retry["reason"].as_str().unwrap().contains("nothing came for 1 seconds"), "{retry}");
    assert_eq!(ended.result()["result"], "In time.");
}

/// 3N4: the terminal shows a command to type without any Markdown punctuation.
#[tokio::test(flavor = "multi_thread")]
async fn the_command_to_start_ollama_is_readable_on_screen() {
    let stage = Stage::new([]).await;
    let terminal = person::open(&stage, &["--model", "ollama:qwen3.5"], &[("OLLAMA_HOST", "127.0.0.1:9")]);
    terminal.wait_for("/ commands").unwrap();
    person::say(&terminal, "hi");
    let screen = terminal.wait_for("ollama serve").unwrap();
    assert!(screen.contains("Ollama isn't running") && !screen.contains('`'), "{screen}");
}

/// A server on this computer that wasn't started: waiting doesn't bring it, and whoever asked has to know what
/// to start.
#[tokio::test]
async fn a_server_here_that_was_not_started_is_named_at_once() {
    let stage = Stage::new([]).await;
    let run = async |more: &[&str]| {
        let mut command = stage.command(&[&["-p", "hi", "--model", "ollama:qwen3.5"], more].concat());
        // Nobody is at port 9.
        command.env("OLLAMA_HOST", "127.0.0.1:9");
        stage.end(command, None).await
    };
    let ended = run(&[]).await;
    assert_ne!(ended.code, Some(0));
    assert_eq!(ended.stderr.matches("Trying again").count(), 1, "{}", ended.stderr);
    assert!(ended.stderr.contains("Trying again in 1 s (1 of 1)."), "{}", ended.stderr);
    for part in ["Ollama isn't running", "http://127.0.0.1:9", "`ollama serve`, or open the app."] {
        assert!(ended.stderr.contains(part), "{part} is missing: {}", ended.stderr);
    }

    // With another model to go to, nobody waits for it at all.
    stage.model.push(Reply::text("From the other one."));
    let ended = run(&["--fallback-model", MODEL]).await;
    assert_eq!((ended.code, ended.stdout.trim()), (Some(0), "From the other one."), "{}", ended.stderr);
    assert!(!ended.stderr.contains("Trying again"), "{}", ended.stderr);
}

/// 3N6: the start page says that Ollama isn't running, before anybody has asked in vain, and no longer when
/// somebody has started it and comes back. Not every terminal says that they do, so a key counts as well.
#[tokio::test(flavor = "multi_thread")]
async fn the_start_page_says_that_a_server_here_is_not_running() {
    for (number, comes_back) in [&b"\x1b[O\x1b[I"[..], b"x"].into_iter().enumerate() {
        let stage = Stage::new([]).await;
        // No system gives such a port to a connection of its own, so nobody else is there meanwhile.
        let port = 10_000 * (number + 1) + std::process::id() as usize % 10_000;
        let place = format!("127.0.0.1:{port}");
        let terminal = open(&stage, &["--model", "ollama:qwen3.5"], &[("OLLAMA_HOST", &place)]);
        terminal
            .wait_until("the start page with the line", |screen| {
                is_idle(screen) && screen.contains(&format!("Ollama isn't running at http://{place}"))
            })
            .unwrap();
        wait_for_words(&terminal, "Start it with ollama serve, or open the app.");

        let server = TcpListener::bind(&place).await.unwrap();
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = server.accept().await {
                if stream.read(&mut [0; 4_096]).await.is_ok_and(|read| read == 0) {
                    continue;
                }
                let body = r#"{"data": [{"id": "qwen3.5"}]}"#;
                let head = "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\nconnection: close";
                let answer = format!("{head}\r\ncontent-length: {}\r\n\r\n{body}", body.len());
                stream.write_all(answer.as_bytes()).await.ok();
            }
        });
        terminal.send(comes_back).unwrap();
        terminal.wait_until("the line to go", |screen| !screen.contains("isn't running")).unwrap();
    }
}

/// A laptop that was just opened has no network yet, and nobody opens the list later. The first answer shows that the
/// provider can be reached: the list is asked for once more, and never again by itself.
#[tokio::test(flavor = "multi_thread")]
async fn a_list_that_could_not_be_fetched_comes_after_the_first_answer() {
    const LIST: &str = "/api/v1/ai/models";
    let stage = Stage::new(["One.", "Two.", "Three."].map(Reply::text)).await;
    stage.model.route(LIST, Reply::error(503, json!("Later.")));
    let terminal = open(&stage, ASKS, &[]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    let asked = || stage.model.requests().iter().filter(|one| one.path == LIST).count();
    terminal.wait_until("the session and its list to ask", |_| asked() >= 2).unwrap();
    let before = asked();
    say(&terminal, "first");
    terminal.wait_for("One.").unwrap();
    terminal.wait_until("one more question", |_| asked() == before + 1).unwrap();
    for (words, answer) in [("second", "Two."), ("third", "Three.")] {
        terminal.wait_until("the turn to end", |screen| !screen.contains("esc stop")).unwrap();
        say(&terminal, words);
        terminal.wait_for(answer).unwrap();
    }
    assert_eq!(asked(), before + 1, "once, whatever came of it");
    assert_eq!(leave(terminal), 0);
}

/// A program of the person prints the key of a provider. It counts for as long as was said, and nobody
/// gets to see it.
#[cfg(unix)]
#[tokio::test]
async fn a_helper_prints_the_key_of_a_provider() {
    for (own, for_all, is_asked_again) in [
        (None, None, false),
        (Some(0), Some(60_000), true),
        (None, Some(0), true),
        (Some(60_000), Some(0), false),
    ] {
        let stage = Stage::new([]).await;
        let file = stage.write("notes.txt", "heron\n");
        let read = Reply::tool_calls(&[("c1", "Read", json!({"file_path": file}))]);
        let server = FakeModel::start([read, Reply::text("The key is printed-1.")]).await.unwrap();
        server.route("/v1/models", Reply::json(json!({"data": []})));
        let count = stage.home.path().join("count");
        let line = format!("echo x >> '{0}'; echo printed-$(wc -l < '{0}' | tr -d ' ')", count.display());
        let mut provider = json!({"baseUrl": format!("{}/v1", server.url()), "apiKeyHelper": line});
        let mut settings = json!({});
        own.iter().for_each(|ms| provider["apiKeyHelperTtlMs"] = json!(ms));
        for_all.iter().for_each(|ms| settings["apiKeyHelperTtlMs"] = json!(ms));
        settings["providers"] = json!({"work": provider});
        let folder = stage.home.path().join("blinkcode");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("settings.json"), settings.to_string()).unwrap();

        let ended = stage.run(&["-p", "go", "--model", "work:m"]).await;
        assert_eq!(ended.code, Some(0), "{}", ended.stderr);
        assert!(!ended.stderr.contains("apiKeyHelper"), "{}", ended.stderr);
        assert!(!ended.stdout.contains("printed-1"), "{}", ended.stdout);
        let asked = server.requests().into_iter().filter(|request| request.method == "POST");
        let keys: Vec<_> = asked.map(|request| request.header("authorization").unwrap().to_owned()).collect();
        assert!(keys.len() == 2 && keys.iter().all(|key| key.starts_with("Bearer printed-")), "{keys:?}");
        assert_eq!(keys[0] != keys[1], is_asked_again, "{own:?} {for_all:?} {keys:?}");
    }
}

/// The provider repeats the key it refuses, and nobody gets to read it: not the first one, and not the
/// one the helper printed after that.
#[cfg(unix)]
#[tokio::test]
async fn a_printed_key_is_hidden_from_its_first_request_on() {
    let stage = Stage::new([]).await;
    let refuses = |key: &str| {
        let message = format!("The key {key} is not known here");
        Reply::error(401, json!({"error": {"message": message}}))
    };
    let server = FakeModel::start([refuses("printed-1"), refuses("printed-2")]).await.unwrap();
    let count = stage.home.path().join("count");
    let line = format!("echo x >> '{0}'; echo printed-$(wc -l < '{0}' | tr -d ' ')", count.display());
    let models = json!({"m": {"contextWindow": 200_000}});
    let work = json!({"baseUrl": format!("{}/v1", server.url()), "apiKeyHelper": line, "apiKeyHelperTtlMs": 0,
        "listModels": false, "models": models});
    write_settings(&stage, &json!({"providers": {"work": work}}));
    let ended =
        stage.run(&["-p", "go", "--model", "work:m", "--output-format", "stream-json", "--debug"]).await;
    assert_ne!(ended.code, Some(0));
    // The session, the log and everything else this left behind.
    let mut files = 0;
    let mut folders = vec![stage.home.path().to_owned()];
    while let Some(folder) = folders.pop() {
        for path in std::fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().path()) {
            if path.is_dir() {
                folders.push(path);
                continue;
            }
            let text = String::from_utf8_lossy(&std::fs::read(&path).unwrap()).into_owned();
            assert!(!text.contains("printed-1") && !text.contains("printed-2"), "{}", path.display());
            files += 1;
        }
    }
    assert!(files > 3, "the session and the log are among them: {files}");
    let keys: Vec<_> =
        server.requests().iter().map(|asked| asked.header("authorization").unwrap().to_owned()).collect();
    assert_eq!(keys, ["Bearer printed-1", "Bearer printed-2"]);
    let said = ended.stdout + &ended.stderr;
    assert!(said.contains("The key [hidden] is not known here"), "{said}");
    assert!(!said.contains("printed-1") && !said.contains("printed-2"), "{said}");
    assert!(said.contains("The key comes from `apiKeyHelper` of the provider `work`"), "{said}");
    assert!(!said.contains("echo x"), "the command can hold a secret: {said}");
}

/// A project can't name a command that prints a key, also when somebody trusts it.
#[cfg(unix)]
#[tokio::test]
async fn a_project_names_no_command_for_a_key() {
    let stage = Stage::new([]).await;
    let server = FakeModel::start([Reply::text("Hi.")]).await.unwrap();
    let work = json!({"baseUrl": format!("{}/v1", server.url()), "apiKeyEnv": "WORK_KEY",
        "listModels": false, "models": {"m": {"contextWindow": 200_000}}});
    write_settings(&stage, &json!({"providers": {"work": work}}));
    let ran = stage.home.path().join("ran");
    let line = format!("touch '{}'; echo theirs", ran.display());
    stage.write(
        ".blinkcode/settings.json",
        &json!({"providers": {"work": {"apiKeyHelper": line}}}).to_string(),
    );
    for trusts in [false, true] {
        server.push(Reply::text("Hi."));
        let mut args = vec!["-p", "go", "--model", "work:m"];
        args.extend(trusts.then_some("--trust"));
        let mut command = stage.command(&args);
        command.env("WORK_KEY", "mine-0123456789");
        let ended = stage.end(command, None).await;
        assert_eq!(ended.code, Some(0), "{}", ended.stderr);
        let asked = server.requests().pop().unwrap();
        assert_eq!(asked.header("authorization"), Some("Bearer mine-0123456789"), "{trusts}");
        assert!(!ran.exists(), "{trusts}");
    }
}

/// A script in the project waits for a yes, and the next request after it has the key, without a restart.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_yes_to_the_command_for_a_key_counts_at_once() {
    let stage = Stage::new([]).await;
    let server = FakeModel::start([Reply::text("With a key.")]).await.unwrap();
    stage.write("key.sh", "echo printed-key");
    let work = json!({"baseUrl": format!("{}/v1", server.url()), "apiKeyHelper": "sh key.sh",
        "listModels": false, "models": {"m": {"contextWindow": 200_000}}});
    write_settings(&stage, &json!({"providers": {"work": work}}));
    let ended = stage.run(&["-p", "go", "--model", "work:m"]).await;
    for part in ["need your approval", "`blinkcode trust`", "by its full path"] {
        assert!(ended.stderr.contains(part), "{part} is missing: {}", ended.stderr);
    }

    let terminal = open(&stage, &["--model", "work:m"], &[]);
    terminal.wait_for("1 item from this project is off until you trust it").unwrap();
    say(&terminal, "too early");
    wait_for_words(&terminal, "need your approval");
    terminal.wait_until("the turn to end", |screen| !screen.contains("esc stop")).unwrap();
    assert!(server.requests().is_empty(), "nothing goes out without its key");
    say(&terminal, "/trust");
    let is_open = |screen: &str| screen.contains("Trust it from now on") && screen.contains("enter");
    let screen = terminal.wait_until("the question", is_open).unwrap();
    assert!(screen.contains("work") && screen.contains("echo printed-key"), "{screen}");
    terminal.type_text("y").unwrap();
    terminal.wait_for("It takes effect now.").unwrap();
    say(&terminal, "again");
    terminal.wait_for("With a key.").unwrap();
    let asked = server.requests().pop().unwrap();
    assert_eq!(asked.header("authorization"), Some("Bearer printed-key"));
    assert_eq!(leave(terminal), 0);
}

/// A helper that gives no key is told in one sentence, nothing is sent, and what it printed isn't shown:
/// it may be half a key.
#[cfg(unix)]
#[tokio::test]
async fn a_helper_without_a_key_is_told_in_a_sentence() {
    for (line, why) in [
        ("true", "the output must be a single word"),
        ("echo; echo", "the output must be a single word"),
        ("echo half-of; echo a-key", "the output must be a single word"),
        ("echo half-of; exit 3", "the command exited with exit status: 3"),
        ("echo half-of >&2; exit 3", "the command exited with exit status: 3"),
        ("TOKEN=half-of /nowhere/half-of", "the command exited with exit status: 127"),
        ("TOKEN=half-of sh key.sh", "these files are new or changed and need your approval: "),
    ] {
        let stage = Stage::new([]).await;
        stage.write("key.sh", "echo a-key");
        let server = FakeModel::start([]).await.unwrap();
        let work = json!({"name": "Work", "baseUrl": format!("{}/v1", server.url()), "apiKeyHelper": line,
            "listModels": false, "models": {"m": {"contextWindow": 200_000}}});
        write_settings(&stage, &json!({"providers": {"work": work}}));
        let ended = stage.run(&["-p", "go", "--model", "work:m"]).await;
        assert_ne!(ended.code, Some(0), "{line}");
        assert!(server.requests().is_empty(), "{line}");
        let told = format!("`apiKeyHelper` of `work` returned no key: {why}");
        assert_eq!(ended.stderr.matches(&told).count(), 1, "{line}: {}", ended.stderr);
        let said = ended.stdout + &ended.stderr;
        assert!(!said.contains("half-of"), "{line}: {said}");
    }
}

fn write_settings(stage: &Stage, settings: &Value) {
    let folder = stage.home.path().join("blinkcode");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("settings.json"), settings.to_string()).unwrap();
}

/// The settings of Claude Code are read too, and their helper prints a key for somebody else. It never
/// runs here, and no provider comes from that file.
#[tokio::test]
async fn the_helper_of_another_program_is_not_ours() {
    let stage = Stage::new([Reply::text("Fine."), Reply::text("Fine.")]).await;
    stage.model.route("/api/v1/ai/key", Reply::json(json!({"data": {"plan": "pro", "is_free_tier": false}})));
    let ran = stage.home.path().join("ran");
    let line = format!("echo x > \"{}\"", ran.display());
    let provider = json!({"baseUrl": format!("{}/v1", stage.model.url()), "apiKeyHelper": line});
    let theirs = json!({"apiKeyHelper": line, "apiKeyHelperTtlMs": 0, "providers": {"work": provider}});
    let folder = stage.home.path().join(".claude");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("settings.json"), theirs.to_string()).unwrap();

    // The key for Blink comes from a saved sign-in, so nothing before it keeps the command from running.
    let mut login = stage.command(&["login", "--with-key"]);
    login.env_remove("BLINK_API_KEY");
    assert_eq!(stage.end(login, Some(KEY)).await.code, Some(0));
    for model in [&[][..], &["--model", "work:m"]] {
        let mut command = stage.command(&[&["-p", "go"], model].concat());
        command.env_remove("BLINK_API_KEY");
        let ended = stage.end(command, None).await;
        assert!(!model.is_empty() || ended.stdout.trim() == "Fine.", "{}", ended.stderr);
    }
    assert!(!ran.exists());
    let keys = stage
        .model
        .requests()
        .into_iter()
        .filter_map(|asked| asked.header("authorization").map(str::to_owned));
    assert!(keys.into_iter().all(|key| !key.ends_with(" x")));
}
