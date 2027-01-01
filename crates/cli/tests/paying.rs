//! Signing in, signing out and adding money inside a running session, by a person at a real
//! terminal.

#![allow(clippy::unwrap_used, reason = "a test that can't start its program should fail")]

mod support;

use blinkcode_testkit::look::is_idle;
use blinkcode_testkit::{FakeModel, Key, Reply, Terminal};
use serde_json::{Value, json};
use support::{person::*, *};

const ENDED: &str = "The sign-in saved on this computer no longer works.";
const USED_UP: &str = "Your AI balance and your plan credits are used up.";
const NEW: &str = "blnk_ak_NEWNEWNEWNEWNEWNEWNEWNEWNEW";

fn refusal(status: u16, code: &str) -> Reply {
    Reply::error(status, json!({"error": {"code": code, "message": "No."}}))
}

fn account(stage: &Stage, balance: f64, workspace: &str) {
    let route = |path: &str, body: Value| stage.model.route(path, Reply::json(body));
    route("/api/v1/ai/key", json!({"data": {"plan": "pro", "is_free_tier": false}}));
    route("/api/v1/ai/credits", json!({"data": {"remaining": balance, "plan_credits": 0}}));
    let named = json!({"balance": {"workspace": {"id": workspace, "name": workspace}}});
    route("/api/usage/summary", named);
    let new =
        json!({"key": NEW, "workspace_id": workspace, "workspace_name": workspace, "email": "a@example.com"});
    route("/api/auth/cli-token", new);
}

/// Signs in as wsp_1 with a file, as a person does, and not with a variable.
async fn signed_in() -> Stage {
    let stage = Stage::new([]).await;
    account(&stage, 5.0, "wsp_1");
    let config = stage.home.path().join(".config/blink");
    std::fs::create_dir_all(&config).unwrap();
    let text = format!("[default]\napi_key = \"{KEY}\"\nworkspace_id = \"wsp_1\"\n");
    std::fs::write(config.join("config.toml"), text).unwrap();
    stage
}

/// Over SSH, and with no page that a browser of this computer could open.
const OVER_SSH: [(&str, &str); 3] = [
    ("BLINK_API_KEY", ""),
    ("SSH_CONNECTION", "10.0.0.1 1 10.0.0.2 22"),
    ("BLINKCODE_CONSOLE_URL", "http://127.0.0.1:9"),
];

/// An edit and then the refusal, so that going on has something it must not do twice.
fn edits_and_then(stage: &Stage, refused: Reply) {
    let path = stage.write("count.txt", "0\n");
    let edit = json!({"file_path": path, "old_string": "0\n", "new_string": "0\n1\n"});
    stage.model.push(Reply::tool_calls(&[("r", "Read", json!({"file_path": path}))]));
    stage.model.push(Reply::tool_calls(&[("e", "Edit", edit)]));
    stage.model.push(refused);
}

/// The person comes back from the browser of another computer.
fn finish_in_browser(terminal: &Terminal) {
    terminal.wait_for("Paste here").unwrap();
    // The address breaks over the rows of the window.
    let screen: String = terminal.screen().split_whitespace().collect();
    let value = |name: &str| {
        let start = screen.find(&format!("{name}=")).unwrap() + name.len() + 1;
        screen[start..].split('&').next().unwrap().to_owned()
    };
    let (port, state) = (value("port"), value("state"));
    terminal.paste(&format!("http://localhost:{port}/callback?code=c0de&state={state}")).unwrap();
    terminal.wait_for("Pasted,").unwrap();
    terminal.press(Key::Enter).unwrap();
}

fn keys_of(stage: &Stage) -> Vec<String> {
    let requests = stage.model.requests();
    let asked = requests.iter().filter(|request| request.path.ends_with("/chat/completions"));
    asked.map(|request| request.header("authorization").unwrap().replace("Bearer ", "")).collect()
}

/// F-0012: the draft and the conversation stay, and the turn goes on where it stopped. The edit
/// from before is not made again.
#[tokio::test(flavor = "multi_thread")]
async fn a_sign_in_that_ended_is_renewed_and_the_turn_goes_on() {
    renew(&[]).await;
}

/// The same where the window isn't ours alone.
#[tokio::test(flavor = "multi_thread")]
async fn a_sign_in_is_renewed_between_the_lines_of_a_shell() {
    renew(&["--inline"]).await;
}

async fn renew(more: &[&str]) {
    let stage = signed_in().await;
    edits_and_then(&stage, refusal(401, "invalid_api_key"));
    let terminal = open(&stage, &[&["--permission-mode", "bypass"], more].concat(), &OVER_SSH);
    say(&terminal, "count");
    terminal.wait_for(ENDED).unwrap();
    // Somebody writes on first, and signs in after that.
    terminal.type_text("half a thought").unwrap();
    terminal.wait_for_marked("half a thought").unwrap();
    terminal.press(Key::Ctrl('p')).unwrap();
    terminal.type_text("login").unwrap();
    terminal.wait_for("/login").unwrap();
    stage.model.push(Reply::text("Counted."));
    terminal.press(Key::Enter).unwrap();
    finish_in_browser(&terminal);
    terminal.wait_for("Counted.").unwrap();
    terminal.wait_for_marked("half a thought").unwrap();
    // With --inline it may stand above the window.
    let all = terminal.scrollback();
    assert!(all.contains("count.txt"), "the conversation is there\n{all}");
    assert_eq!(stage.read("count.txt"), "0\n1\n");
    assert_eq!(keys_of(&stage), [KEY, KEY, KEY, NEW]);
    let asked = stage.asked();
    assert_eq!(asked[2]["messages"], asked[3]["messages"], "the same request, and nothing was typed again");
    terminal.press(Key::Ctrl('u')).unwrap();
    terminal.wait_until("an empty prompt", is_idle).ok();
    assert_eq!(leave(terminal), 0);
    for file in files(stage.home.path()) {
        let text = String::from_utf8_lossy(&std::fs::read(&file).unwrap()).into_owned();
        assert!(!text.contains(KEY), "the old key is in {}", file.display());
        assert_eq!(text.contains(NEW), file.ends_with(".config/blink/config.toml"), "{}", file.display());
    }
}

fn files(folder: &std::path::Path) -> Vec<std::path::PathBuf> {
    let paths = std::fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().path());
    paths.flat_map(|path| if path.is_dir() { files(&path) } else { vec![path] }).collect()
}

/// MODEL-340, 4P14: credits paid until somebody signed in to an account with money in it. The page of models knows before the
/// next answer, and so does what a limit sets aside.
#[tokio::test(flavor = "multi_thread")]
async fn after_a_sign_in_the_new_account_says_what_pays() {
    let stage = signed_in().await;
    stage.has_models(&[(MODEL, 200_000), ("zai/glm-5.4", 200_000)]);
    let left = |balance: f64| {
        let left = json!({"data": {"remaining": balance, "plan_credits": 100}});
        stage.model.route("/api/v1/ai/credits", Reply::json(left));
    };
    left(0.0);
    let terminal = open(&stage, &["--max-budget-usd", "0.10"], &OVER_SSH);
    terminal.wait_for("Blink Pro").unwrap();
    let opens = |words: &str| {
        terminal.type_text("/model ").unwrap();
        terminal.wait_for(words).unwrap();
        terminal.press(Key::Escape).unwrap();
        terminal.wait_until("an empty prompt", is_idle).unwrap();
    };
    opens("Credits per million tokens");
    let paid = json!({"prompt_tokens": 1_000, "completion_tokens": 10, "cost": 0.0035, "credits": 0.014,
        "paid_with": "plan_credits"});
    stage.model.push(Reply::chunks(vec![
        json!({"choices": [{"index": 0, "delta": {"content": "By credits."}, "finish_reason": "stop"}]}),
        json!({"choices": [], "usage": paid}),
    ]));
    say(&terminal, "one");
    terminal.wait_for("By credits.").unwrap();
    terminal.wait_until("the turn to end", |screen| !screen.contains("esc stop")).unwrap();

    left(50.0);
    say(&terminal, "/login");
    finish_in_browser(&terminal);
    wait_for_words(&terminal, "You are signed in, and wsp_1 pays");
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    opens("  $ per million tokens");
    stage.model.push(Reply::text("By the balance."));
    say(&terminal, "two");
    terminal.wait_for("By the balance.").unwrap();
    let most = |call: usize| stage.asked()[call]["max_tokens"].as_u64().unwrap();
    assert!(most(0) <= 6_000, "3.33 times the price: {}", most(0));
    assert_eq!(most(1), 8_000, "all that the model can, at the price itself");
    assert_eq!(leave(terminal), 0);
}

/// Somebody else's money is spent only after a yes, and the way out is marked.
#[tokio::test(flavor = "multi_thread")]
async fn another_workspace_pays_only_after_a_yes() {
    let stage = signed_in().await;
    edits_and_then(&stage, refusal(401, "invalid_api_key"));
    account(&stage, 5.0, "wsp_2");
    let terminal = open(&stage, &["--permission-mode", "bypass"], &OVER_SSH);
    say(&terminal, "count");
    terminal.wait_for(ENDED).unwrap();
    terminal.wait_for("enter").unwrap();
    terminal.press(Key::Enter).unwrap();
    finish_in_browser(&terminal);
    terminal.wait_for("“wsp_2” would pay").unwrap();
    terminal.wait_for("enter").unwrap();
    assert_eq!(keys_of(&stage), [KEY; 3], "nothing went out yet");
    stage.model.push(Reply::text("Counted."));
    terminal.press(Key::Down).unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("Counted.").unwrap();
    assert_eq!(keys_of(&stage), [KEY, KEY, KEY, NEW]);
    assert_eq!(leave(terminal), 0);
}

/// F-0015: a link, a wait that ends by itself, and the same turn goes on.
#[tokio::test(flavor = "multi_thread")]
async fn when_the_money_is_there_the_turn_goes_on() {
    let stage = signed_in().await;
    edits_and_then(&stage, refusal(402, "insufficient_quota"));
    let terminal = open(&stage, &["--permission-mode", "bypass"], &OVER_SSH);
    until_looked(&stage, &terminal);
    account(&stage, 0.0, "wsp_1");
    say(&terminal, "count");
    terminal.wait_for(USED_UP).unwrap();
    assert!(terminal.screen().contains("/ai/balance"), "the address is text: {}", terminal.screen());
    terminal.wait_for("enter").unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("Waiting for you to finish in the browser").unwrap();
    terminal.wait_for("/ai/balance").unwrap();

    // Esc ends the wait and nothing else.
    terminal.press(Key::Escape).unwrap();
    terminal.wait_for("Stopped waiting for funds").unwrap();
    stage.model.push(refusal(402, "insufficient_quota"));
    say(&terminal, "go on");
    terminal.wait_for(USED_UP).unwrap();
    terminal.wait_for("enter").unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("Waiting for you to finish in the browser").unwrap();
    stage.model.push(Reply::text("Counted."));
    account(&stage, 20.0, "wsp_1");
    terminal.wait_for("Counted.").unwrap();
    assert_eq!(stage.read("count.txt"), "0\n1\n");
    let asked = stage.asked();
    let last = asked.len() - 1;
    assert_eq!(asked[last - 1]["messages"], asked[last]["messages"], "nobody typed it again");
    assert_eq!(leave(terminal), 0);
}

/// The plan stands on the first screen beside the model, as soon as the account has said it.
#[tokio::test(flavor = "multi_thread")]
async fn the_first_screen_names_the_plan() {
    let stage = signed_in().await;
    let terminal = open(&stage, ASKS, &[("BLINK_API_KEY", "")]);
    terminal.wait_for("Blink Pro").unwrap();
}

/// There is money, and one call wants more: nobody is told that all of it is gone.
#[tokio::test(flavor = "multi_thread")]
async fn too_little_for_one_call_is_not_called_used_up() {
    let stage = signed_in().await;
    account(&stage, 0.5, "wsp_1");
    stage.model.push(refusal(402, "insufficient_quota"));
    let script = stage.run(&["-p", "hello"]).await;
    let said = &script.stderr;
    assert!(said.contains("What is left doesn't cover this call. Add money: "), "{said}");
    stage.model.push(refusal(402, "insufficient_quota"));
    let terminal = open(&stage, &[], &OVER_SSH);
    say(&terminal, "hello");
    terminal.wait_for("What is left doesn't cover this call.").unwrap();
    let screen = terminal.wait_for("enter").unwrap();
    assert!(screen.contains("/ai/balance") && !screen.contains("used up"), "{screen}");
    terminal.press(Key::Escape).unwrap();
    assert_eq!(leave(terminal), 0);
}

/// Nobody on the Free plan is sent to a page that refuses them, or types in vain first. When there
/// is a plan, this goes on.
#[tokio::test(flavor = "multi_thread")]
async fn the_free_plan_is_said_at_the_start_and_a_new_plan_ends_it() {
    let stage = signed_in().await;
    stage.model.route("/api/v1/ai/key", Reply::json(json!({"data": {"plan": "free", "is_free_tier": true}})));
    let terminal = open(&stage, &[], &OVER_SSH);
    terminal.wait_for("the Free plan has no models yet").unwrap();
    let screen = terminal.wait_for("enter").unwrap();
    assert!(screen.contains("/pricing") && !screen.contains("/ai/balance"), "{screen}");
    assert!(screen.contains("Use my own API key") && screen.contains("on this computer"), "{screen}");
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("Waiting for you to finish in the browser").unwrap();
    account(&stage, 5.0, "wsp_1");
    terminal.wait_for("It is done").unwrap();
    stage.model.push(Reply::text("Hello."));
    say(&terminal, "hi");
    terminal.wait_for("Hello.").unwrap();
    assert_eq!(leave(terminal), 0);
}

/// F-0005: the key is in no file, no request goes out with it, and the next prompt offers to sign in.
#[tokio::test(flavor = "multi_thread")]
async fn logout_forgets_the_key_and_the_next_prompt_offers_to_sign_in() {
    let stage = signed_in().await;
    let terminal = open(&stage, &[], &OVER_SSH);
    say(&terminal, "/logout");
    terminal.wait_for("Signed out of").unwrap();
    say(&terminal, "hello");
    terminal.wait_for("You are signed out.").unwrap();
    assert!(stage.asked().is_empty(), "nothing goes out without a sign-in");
    let has_key =
        |file: &std::path::PathBuf| String::from_utf8_lossy(&std::fs::read(file).unwrap()).contains(KEY);
    assert!(!has_key(&stage.home.path().join(".config/blink/config.toml")));
    // F-0001: signing in from here is the same as from the shell.
    terminal.wait_for("enter").unwrap();
    stage.model.push(Reply::text("Hi."));
    terminal.press(Key::Enter).unwrap();
    finish_in_browser(&terminal);
    terminal.wait_for("Hi.").unwrap();
    assert_eq!(keys_of(&stage), [NEW]);
    assert_eq!(leave(terminal), 0);
    // Windows lets nobody read the files that a running program has locked, so they are read now.
    assert!(!files(stage.home.path()).iter().any(has_key));
}

/// F-0005, F-0358: a session that began with another provider and went over to Blink is signed out like
/// any other. What goes wrong at the other provider is never put on the account.
#[tokio::test(flavor = "multi_thread")]
async fn logout_reaches_an_account_that_came_later() {
    let stage = signed_in().await;
    let here = FakeModel::start([Reply::text("From here.")]).await.unwrap();
    here.route("/v1/models", Reply::json(json!({"data": [{"id": "heron-9", "context_length": 200_000}]})));
    let folder = stage.home.path().join("blinkcode");
    std::fs::create_dir_all(&folder).unwrap();
    let own = json!({"providers": {"here": {"baseUrl": format!("{}/v1", here.url())}}});
    std::fs::write(folder.join("settings.json"), own.to_string()).unwrap();
    stage.has_models(&[("zai/glm-5.4", 200_000)]);
    stage.model.push(Reply::text("From Blink."));

    let terminal = open(&stage, &["--model", "here:heron-9"], &OVER_SSH);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    say(&terminal, "/model blink:zai/glm-5.4");
    wait_for_model(&terminal, "glm-5.4");
    say(&terminal, "first");
    terminal.wait_for("From Blink.").unwrap();
    assert_eq!(keys_of(&stage), [KEY]);
    say(&terminal, "/logout");
    terminal.wait_for("Signed out of").unwrap();
    say(&terminal, "second");
    terminal.wait_for("You are signed out.").unwrap();
    assert_eq!(keys_of(&stage).len(), 1, "nothing goes out after the sign-out");
    terminal.wait_for("enter").unwrap();
    terminal.press(Key::Escape).unwrap();
    // The other provider has nothing to do with it.
    say(&terminal, "/model here:heron-9");
    wait_for_model(&terminal, "heron-9");
    say(&terminal, "third");
    terminal.wait_for("From here.").unwrap();
    here.push(Reply::error(401, json!({"error": {"message": "wrong key over here"}})));
    say(&terminal, "fourth");
    terminal.wait_for("wrong key over here").unwrap();
    assert!(!terminal.screen().contains("You are signed out."), "{}", terminal.screen());
    assert_eq!(leave(terminal), 0);
}

/// F-0005: the session runs on another provider and Blink only stands in. After a sign-out it doesn't any
/// more, also when the session went over to Blink and back in between.
#[tokio::test(flavor = "multi_thread")]
async fn logout_reaches_a_model_that_only_stands_in() {
    for goes_over in [false, true] {
        let stage = signed_in().await;
        stage.has_models(&[("zai/glm-5.4", 200_000)]);
        let here = FakeModel::start([]).await.unwrap();
        here.route(
            "/v1/models",
            Reply::json(json!({"data": [{"id": "heron-9", "context_length": 200_000}]})),
        );
        let folder = stage.home.path().join("blinkcode");
        std::fs::create_dir_all(&folder).unwrap();
        let own = json!({
            "providers": {"here": {"baseUrl": format!("{}/v1", here.url())}}, "fallbackModels": ["zai/glm-5.4"],
        });
        std::fs::write(folder.join("settings.json"), own.to_string()).unwrap();
        // The first provider is out for every question, so the stand-in is asked at once.
        let gone = || Reply::error(404, json!({"error": {"code": "model_not_found", "message": "gone"}}));
        let terminal = open(&stage, &["--model", "here:heron-9"], &OVER_SSH);
        terminal.wait_until("an empty prompt", is_idle).unwrap();
        here.push(gone());
        stage.model.push(Reply::text("I stand in."));
        say(&terminal, "first");
        terminal.wait_for("I stand in.").unwrap();
        assert_eq!(keys_of(&stage), [KEY]);
        if goes_over {
            say(&terminal, "/model blink:zai/glm-5.4");
            wait_for_model(&terminal, "glm-5.4");
            say(&terminal, "/model here:heron-9");
            wait_for_model(&terminal, "heron-9");
        }
        say(&terminal, "/logout");
        terminal.wait_for("Signed out of").unwrap();
        here.push(gone());
        stage.model.push(Reply::text("I still stand in."));
        say(&terminal, "second");
        terminal.wait_for("You signed out of Blink").unwrap();
        assert_eq!(keys_of(&stage).len(), 1, "nothing goes out after the sign-out");
        assert_eq!(leave(terminal), 0);
    }
}

/// F-0014: one line when the balance is nearly used up, once, and the turn goes on.
#[tokio::test(flavor = "multi_thread")]
async fn a_balance_that_runs_out_is_said_once() {
    let stage = signed_in().await;
    account(&stage, 0.8, "wsp_1");
    stage.model.push(Reply::text("One."));
    stage.model.push(Reply::text("Two."));
    let terminal = open(&stage, &[], &OVER_SSH);
    say(&terminal, "first");
    terminal.wait_for("Your AI balance is down to $0.80").unwrap();
    terminal.wait_for("/ai/balance").unwrap();
    say(&terminal, "second");
    terminal.wait_for("Two.").unwrap();
    assert_eq!(terminal.screen().matches("is down to").count(), 1, "{}", terminal.screen());
    assert_eq!(leave(terminal), 0);
}

/// F-0014: the same for the limit of a key, with the time when it starts again. A full one is no news.
#[tokio::test(flavor = "multi_thread")]
async fn a_limit_that_runs_out_is_said_and_a_full_one_is_not() {
    for (left, warns) in [(4.0, true), (40.0, false)] {
        let stage = signed_in().await;
        let key = json!({"plan": "pro", "is_free_tier": false, "limit": 50, "limit_remaining": left,
            "limit_resets_at": "2027-01-01"});
        stage.model.route("/api/v1/ai/key", Reply::json(json!({"data": key})));
        stage.model.push(Reply::text("One."));
        let terminal = open(&stage, &[], &OVER_SSH);
        say(&terminal, "first");
        terminal.wait_for("One.").unwrap();
        if warns {
            terminal.wait_for("$4.00 are left of the $50.00 limit").unwrap();
            terminal.wait_for("2027-01-01").unwrap();
        } else {
            let asked = |_: &str| {
                stage.model.requests().iter().any(|request| request.path.starts_with("/api/usage/summary"))
            };
            terminal.wait_until("the account to be asked", asked).unwrap();
            stage.model.push(Reply::text("Two."));
            say(&terminal, "second");
            terminal.wait_for("Two.").unwrap();
        }
        assert_eq!(leave_and_read(terminal).contains("are left of"), warns);
    }
}

fn leave_and_read(terminal: Terminal) -> String {
    let screen = terminal.screen();
    assert_eq!(leave(terminal), 0);
    screen
}

/// MODEL-293, F-0005: an agent that is in the middle of its work sends nothing more after a sign-out,
/// and goes on asking nobody.
#[tokio::test(flavor = "multi_thread")]
async fn a_running_agent_sends_nothing_after_logout() {
    let stage = signed_in().await;
    let file = stage.write("a.txt", "apples");
    let gate = std::sync::Arc::new(tokio::sync::Barrier::new(2));
    let task = json!({"description": "dig", "prompt": "Dig deep.", "run_in_background": true});
    stage.model.push(Reply::tool_calls(&[("t", "Task", task)]));
    // Its answer asks for a tool, so there would be a second request.
    let read = Reply::tool_calls(&[("r", "Read", json!({"file_path": file}))]);
    stage.model.answer_to("Dig deep.", read.waits_at(&gate));
    stage.model.push(Reply::text("It digs."));
    let terminal = open(&stage, &[], &OVER_SSH);
    say(&terminal, "go");
    terminal.wait_for("It digs.").unwrap();
    terminal.wait_for("1 agent").unwrap();
    let is_asked = |_: &str| stage.asked().iter().any(|request| last_text(request).contains("Dig deep."));
    terminal.wait_until("the agent to ask", is_asked).unwrap();

    say(&terminal, "/logout");
    terminal.wait_for("Signed out of").unwrap();
    let before = keys_of(&stage).len();
    gate.wait().await;
    // Its answer arrives, the tool runs, and then it can't go on.
    terminal.wait_for("You are signed out.").unwrap();
    terminal.wait_until("the agent to end", |screen| !screen.contains("1 agent")).unwrap();
    assert_eq!(keys_of(&stage).len(), before, "nothing goes out after the sign-out");
    terminal.wait_for("enter").unwrap();
    terminal.press(Key::Escape).unwrap();
    assert_eq!(leave(terminal), 0);
}

/// F-0001: from the shell, from a running session, and at the first start. Each keeps the key, and
/// the next request carries it.
#[tokio::test(flavor = "multi_thread")]
async fn each_of_the_three_ways_signs_in() {
    for way in ["login", "/login", "first start"] {
        let stage = if way == "/login" { signed_in().await } else { Stage::new([]).await };
        account(&stage, 5.0, "wsp_1");
        let args: &[&str] = if way == "login" { &["login"] } else { &[] };
        let mut terminal = open(&stage, args, &OVER_SSH);
        if way == "/login" {
            say(&terminal, "/login");
        }
        if way == "first start" {
            terminal.wait_for("Sign in with Blink").unwrap();
            terminal.press(Key::Enter).unwrap();
        }
        finish_in_browser(&terminal);
        if way == "login" {
            assert_eq!(terminal.wait_for_exit().unwrap(), 0, "{}", terminal.screen());
        } else {
            // The same session goes on with the new key.
            terminal.wait_until("an empty prompt", is_idle).unwrap();
            stage.model.push(Reply::text("Hello."));
            say(&terminal, "hi");
            terminal.wait_for("Hello.").unwrap();
            assert_eq!(keys_of(&stage), [NEW], "{way}");
            assert_eq!(leave(terminal), 0);
        }
        let without_variable = async |args: &[&str]| {
            let mut command = stage.command(args);
            command.env_remove("BLINK_API_KEY");
            stage.end(command, None).await
        };
        assert_eq!(without_variable(&["auth", "status"]).await.code, Some(0), "{way}");
        stage.model.push(Reply::text("Again."));
        assert_eq!(without_variable(&["-p", "again"]).await.stdout, "Again.\n", "{way}");
        assert_eq!(keys_of(&stage).last().unwrap(), NEW, "{way}");
    }
}

/// F-0009: `/status` names the place whose key the request really carried. `keys.rs` goes through
/// every pair of places.
#[tokio::test(flavor = "multi_thread")]
async fn status_in_a_session_names_the_key_that_wins() {
    let stage = signed_in().await;
    let work = "blnk_ak_WORKWORKWORKWORKWORKWORKWORK";
    let mut login = stage.command(&["login", "--with-key", "--profile", "work"]);
    login.env_remove("BLINK_API_KEY");
    assert_eq!(stage.end(login, Some(work)).await.code, Some(0));
    assert_eq!(stage.run(&["auth", "switch", "default"]).await.code, Some(0));
    let variable = "blnk_ak_VARVARVARVARVARVARVARVARVAR";
    for (args, set, key, place) in [
        (&[][..], variable, variable, "BLINK_API_KEY"),
        (&["--profile", "work"], variable, variable, "BLINK_API_KEY"),
        (&["--profile", "work"], "", work, "the saved sign-in \"work\""),
        (&[], "", KEY, "the saved sign-in \"default\""),
    ] {
        let terminal = open(&stage, args, &[&[("BLINK_API_KEY", set)], &OVER_SSH[1..]].concat());
        stage.model.push(Reply::text("Hello."));
        say(&terminal, "hi");
        terminal.wait_for("Hello.").unwrap();
        assert_eq!(keys_of(&stage).last().unwrap(), key);
        say(&terminal, "/status");
        terminal.wait_for(place).unwrap();
        assert_eq!(leave(terminal), 0);
    }
}
