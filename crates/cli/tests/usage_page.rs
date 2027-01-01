//! `/usage` and `/status` in the real program: what somebody pays with, how much is left, and what is new.
#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "a test that can't start its program should fail")]

mod support;

use blinkcode_testkit::{FakeModel, Key, Reply, Terminal, look::is_idle};
use serde_json::{Value, json};
use support::{person::*, *};

/// An answer that credits of the plan paid for.
fn paid_in_credits(text: &str) -> Reply {
    let usage = json!({"prompt_tokens": 9_000, "completion_tokens": 40, "cost": 0.025,
        "credits": 0.1, "paid_with": "plan_credits"});
    let delta = json!({"content": text});
    Reply::chunks(vec![
        json!({"choices": [{"index": 0, "delta": delta, "finish_reason": "stop"}]}),
        json!({"choices": [], "usage": usage}),
    ])
}

fn has_plan(stage: &Stage, plan: Value) {
    stage.model.route("/api/v1/plan", Reply::json(json!({"plan": plan})));
    stage
        .model
        .route("/api/v1/ai/credits", Reply::json(json!({"data": {"remaining": 0, "plan_credits": 970}})));
}

fn max() -> Value {
    json!({"id": "max", "name": "Max", "credits": 1_000, "credits_every": "month", "credits_limit": 1_500,
        "credits_used": 570, "credits_reset_at": "2027-01-14T12:00:00.000Z", "credits_extra": 40})
}

fn ask(stage: &Stage, terminal: &Terminal) {
    stage.model.push(paid_in_credits("Hello."));
    say(terminal, "hi");
    terminal.wait_for("Hello.").unwrap();
    terminal.wait_until("the turn to end", |screen| !screen.contains("esc stop")).unwrap();
}

/// F-0013, F-0642: how much is left, when it is new, how full the conversation is and what it cost, in what the person
/// pays with. Tokens are one key away.
#[tokio::test(flavor = "multi_thread")]
async fn usage_shows_what_is_left_in_credits() {
    let stage = Stage::new([]).await;
    has_plan(&stage, max());
    stage.write("AGENTS.md", "Be brief.");
    let terminal = open(&stage, ASKS, &[]);
    ask(&stage, &terminal);
    say(&terminal, "/cost");
    let screen = terminal.wait_for("38% used").unwrap();
    for words in
        ["Blink Max", "930 of 1,500 left, resets Jan 14, and 40 extra", "% full", "0.1 credits   1 prompt"]
    {
        assert!(screen.contains(words), "{words}: {screen}");
    }
    assert!(!screen.contains('$') && !screen.contains("AI balance"), "nobody paid dollars: {screen}");
    let screen = terminal.wait_for("Last 7 days").unwrap();
    assert!(!screen.contains("Read from the cache"), "{screen}");
    terminal.type_text("d").unwrap();
    let screen = terminal.wait_for("Read at the full price").unwrap();
    assert!(screen.contains("9,000"), "{screen}");
    // 4P14: credits pay, so the only dollars are what one is worth.
    assert!(screen.contains("1 credit is $0.25") && screen.matches('$').count() == 1, "{screen}");
    terminal.press(Key::Escape).unwrap();
    terminal.wait_for("Hello.").unwrap();

    say(&terminal, "/status");
    let screen = terminal.wait_for("Acme, BLINK_API_KEY").unwrap();
    for words in ["blinkcode --resume ", "Ask first", "% full"] {
        assert!(screen.contains(words), "{words}: {screen}");
    }
    // A long folder goes on in the next row.
    let close: String = screen.split_whitespace().collect();
    assert!(close.contains("AGENTS.md"), "{screen}");
    assert!(!screen.contains("Servers"), "there are none: {screen}");
}

/// The service takes some seconds for the name of the workspace, so nobody waits for it. What the account said last is
/// there before it has answered again, also after a new start, and only for the workspace it is about.
#[tokio::test(flavor = "multi_thread")]
async fn usage_has_numbers_before_the_account_answers() {
    let stage = Stage::new([]).await;
    has_plan(&stage, max());
    let silent = || Reply::json(json!({})).hangs_after(0);
    stage.model.route("/api/usage/summary", silent());
    let sign_in = |workspace: &str| {
        let folder = stage.home.path().join(".config/blink");
        std::fs::create_dir_all(&folder).unwrap();
        let text = format!("[default]\napi_key = \"{KEY}\"\nworkspace_id = \"{workspace}\"\n");
        std::fs::write(folder.join("config.toml"), text).unwrap();
    };
    sign_in("wsp_1");
    let signed_in = [("BLINK_API_KEY", "")];
    let mut in_the_shell = stage.command(&["usage"]);
    in_the_shell.env_remove("BLINK_API_KEY");
    let ended = stage.end(in_the_shell, None).await;
    assert!(ended.code == Some(0) && ended.stdout.contains("970 plan credits"), "{}", ended.stderr);

    let terminal = open(&stage, ASKS, &signed_in);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    say(&terminal, "/usage");
    terminal.wait_for("930 of 1,500 left").unwrap();
    assert_eq!(leave(terminal), 0);

    // The question for the plan fails, and that isn't the answer that there is none.
    stage.model.route("/api/v1/plan", Reply::error(503, json!({})));
    let more = json!({"data": {"remaining": 7.5, "plan_credits": 970}});
    stage.model.route("/api/v1/ai/credits", Reply::json(more));
    let asked = || stage.model.requests().iter().filter(|one| one.path == "/api/v1/plan").count();
    let before = asked();
    let terminal = open(&stage, ASKS, &signed_in);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    say(&terminal, "/usage");
    // Once at the start and once for the page, and each time once more.
    let is_over = |screen: &str| screen.contains("$7.50") && asked() >= before + 4;
    let screen = terminal.wait_until("the other answers", is_over).unwrap();
    assert!(screen.contains("930 of 1,500 left"), "{screen}");
    assert_eq!(leave(terminal), 0);

    for path in ["/api/v1/ai/key", "/api/v1/ai/credits", "/api/v1/plan"] {
        stage.model.route(path, silent());
    }
    let terminal = open(&stage, ASKS, &signed_in);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    say(&terminal, "/usage");
    terminal.wait_for("930 of 1,500 left").unwrap();
    drop(terminal);

    sign_in("wsp_2");
    let terminal = open(&stage, ASKS, &signed_in);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    say(&terminal, "/usage");
    terminal.wait_for("Asking your account").unwrap();
    assert!(!terminal.screen().contains("1,500"), "{}", terminal.screen());
    drop(terminal);

    let kept = stage.home.path().join("blinkcode/data/cache/account-wsp_1.json");
    let text = std::fs::read_to_string(&kept).unwrap();
    assert!(text.contains("1500") && !text.contains("blnk_"), "{text}");
    sign_in("wsp_1");
    let mut logout = stage.command(&["logout"]);
    logout.env_remove("BLINK_API_KEY");
    assert_eq!(stage.end(logout, None).await.code, Some(0));
    assert!(!kept.exists(), "nothing stays of somebody who signed out");
}

/// The balance pays before the credits, but these paid for the session: money was added since, or there was too
/// little for a call. The page says who paid, and who pays next.
#[tokio::test(flavor = "multi_thread")]
async fn it_says_who_paid_and_who_pays_next() {
    let stage = Stage::new([]).await;
    stage.model.route("/api/v1/plan", Reply::json(json!({"plan": max()})));
    let credits = json!({"data": {"remaining": 18.16, "plan_credits": 970}});
    stage.model.route("/api/v1/ai/credits", Reply::json(credits));
    let terminal = open(&stage, ASKS, &[]);
    ask(&stage, &terminal);
    say(&terminal, "/usage");
    let screen = terminal.wait_for("AI balance").unwrap();
    for words in
        ["0.1 credits from your plan   1 prompt", "$18.16   pays next while it lasts, then your plan credits"]
    {
        assert!(screen.contains(words), "{words}: {screen}");
    }
}

/// What was spent has one place, `/usage`. A limit on this computer is another thing, and `/status` says of what.
#[tokio::test(flavor = "multi_thread")]
async fn no_two_sums_have_the_same_words() {
    let stage = Stage::new([]).await;
    has_plan(&stage, max());
    let details = |words: &str| {
        let terminal = open(&stage, ASKS, &[]);
        terminal.wait_for("Ask first").unwrap();
        say(&terminal, "/status");
        terminal.wait_for("Acme, BLINK_API_KEY").unwrap();
        let screen = terminal.wait_for(words).unwrap();
        assert_eq!(leave(terminal), 0);
        screen
    };
    let screen = details("Come back");
    assert!(!screen.contains("today") && !screen.contains("Spent"), "{screen}");
    let file = stage.home.path().join("blinkcode/settings.json");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, r#"{"budget": {"dayUsd": 5}}"#).unwrap();
    let screen = details("of $5.00 today");
    assert!(screen.contains("$0.00 of $5.00 today, $0.00 this month, on this computer"), "{screen}");
}

/// An older service doesn't know the limit, so nothing is said about it.
#[tokio::test(flavor = "multi_thread")]
async fn what_the_account_does_not_say_is_left_out() {
    let stage = Stage::new([]).await;
    has_plan(&stage, json!({"id": "max", "name": "Max", "credits": 1_000, "credits_every": "month"}));
    let terminal = open(&stage, ASKS, &[]);
    ask(&stage, &terminal);
    say(&terminal, "/usage");
    let screen = terminal.wait_for("970 left").unwrap().replace("of context used", "");
    assert!(!screen.contains("used") && !screen.contains("resets") && !screen.contains("1,000"), "{screen}");
}

/// The balance paid a part of it, and how much isn't said. So the credits are not all there was.
#[tokio::test(flavor = "multi_thread")]
async fn credits_that_paid_only_a_part_do_not_look_like_all() {
    let usage = json!({"prompt_tokens": 9_000, "completion_tokens": 40, "cost": 0.5, "credits": 0.1,
        "paid_with": "both"});
    let reply = Reply::chunks(vec![
        json!({"choices": [{"index": 0, "delta": {"content": "Hello."}, "finish_reason": "stop"}]}),
        json!({"choices": [], "usage": usage}),
    ]);
    let stage = Stage::new([reply]).await;
    has_plan(&stage, max());
    let terminal = open(&stage, &["--plain", "--permission-mode", "default"], &[]);
    terminal.wait_for("/help lists the commands").unwrap();
    terminal.type_text("hi\r").unwrap();
    terminal.wait_for("Finished").unwrap();
    terminal.type_text("/usage\r").unwrap();
    let screen = terminal.wait_for("Last 7 days: ").unwrap();
    assert!(screen.contains("Last 7 days: over 0.1 credits"), "{screen}");
}

/// A price of one's own says what a call is worth. Who paid for it is still known.
#[tokio::test(flavor = "multi_thread")]
async fn a_price_of_ones_own_does_not_hide_that_credits_paid() {
    let stage = Stage::new([paid_in_credits("Hello.")]).await;
    has_plan(&stage, max());
    let file = stage.home.path().join("blinkcode/settings.json");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let price = json!({"models": {MODEL: {"price": {"input": 1.0, "output": 1.0}}}});
    std::fs::write(file, price.to_string()).unwrap();
    let terminal = open(&stage, &["--plain", "--permission-mode", "default"], &[]);
    terminal.wait_for("/help lists the commands").unwrap();
    terminal.type_text("hi\r").unwrap();
    terminal.wait_for("Finished").unwrap();
    terminal.type_text("/usage\r").unwrap();
    let screen = terminal.wait_for("Last 7 days: ").unwrap();
    assert!(screen.contains("Last 7 days: 0.1 credits") && !screen.contains('$'), "{screen}");
}

/// Moves a session back to a version that didn't write down who paid.
fn by_an_old_version(folder: &std::path::Path) -> usize {
    let mut changed = 0;
    for path in std::fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().path()) {
        if path.is_dir() {
            changed += by_an_old_version(&path);
        } else if path.extension().is_some_and(|ending| ending == "jsonl") {
            let text = std::fs::read_to_string(&path).unwrap();
            let own = format!("\"version\":\"{}\"", env!("CARGO_PKG_VERSION"));
            assert!(text.contains(&own), "{text}");
            std::fs::write(&path, text.replace(&own, "\"version\":\"0.1.1\"")).unwrap();
            changed += 1;
        }
    }
    changed
}

/// 2L1: up to 0.1.2 nobody wrote down who paid. For somebody with credits those were no dollars, and how many
/// credits it was is not known, so that is said. Whoever has only dollars paid in dollars.
#[tokio::test(flavor = "multi_thread")]
async fn what_an_old_version_did_not_write_down_is_not_made_up() {
    let usage = json!({"prompt_tokens": 9_000, "completion_tokens": 40, "cost": 0.5});
    let stage = Stage::new([]).await;
    let reply = Reply::chunks(vec![
        json!({"choices": [{"index": 0, "delta": {"content": "Hello."}, "finish_reason": "stop"}]}),
        json!({"choices": [], "usage": usage}),
    ]);
    stage.model.push(reply);
    stage.run(&["-p", "hi"]).await;
    assert_eq!(by_an_old_version(stage.home.path()), 1);
    let shown = |args: &[&str], words: &str| {
        let terminal = open(&stage, &[&["--plain", "--permission-mode", "default"], args].concat(), &[]);
        terminal.wait_for("/help lists the commands").unwrap();
        terminal.type_text("/usage\r").unwrap();
        terminal.wait_for(words).unwrap()
    };
    stage.model.route("/api/v1/plan", Reply::json(json!({"plan": null})));
    let dollars = json!({"data": {"remaining": 5.0, "plan_credits": 0}});
    stage.model.route("/api/v1/ai/credits", Reply::json(dollars));
    shown(&[], "Last 7 days: $0.50");

    has_plan(&stage, max());
    let screen = shown(&[], "Last 7 days: ");
    assert!(screen.contains("Last 7 days: about 2 credits, test/model 100%"), "{screen}");
    let screen = shown(&["--continue"], "Last 7 days: ");
    assert!(screen.contains("This session: about 2 credits") && !screen.contains('$'), "{screen}");
    stage.model.push(paid_in_credits("Hello."));
    stage.run(&["-p", "hi"]).await;
    let screen = shown(&[], "Last 7 days: ");
    assert!(screen.contains("Last 7 days: about 2.1 credits"), "{screen}");
}

/// 4P14: whoever is quicker than the session that goes on still gets its numbers, on the screen and in plain lines.
#[tokio::test(flavor = "multi_thread")]
async fn a_page_that_is_asked_for_at_once_has_what_was_used_before() {
    let stage = Stage::new([paid_in_credits("Hello.")]).await;
    has_plan(&stage, max());
    stage.run(&["-p", "hi"]).await;
    let mut plain = open(&stage, &["--plain", "--continue", "--permission-mode", "default"], &[]);
    plain.type_text("/usage\r").unwrap();
    let screen = plain.wait_for("This session: ").unwrap();
    assert!(screen.contains("This session: 0.1 credits, 1 prompt"), "{screen}");
    // While it is open here, another window gets a copy, which has used nothing itself.
    plain.type_text("/exit\r").unwrap();
    plain.wait_for_exit().unwrap();
    let terminal = open(&stage, &[ASKS, &["--continue"]].concat(), &[]);
    say(&terminal, "/usage");
    terminal.wait_for("0.1 credits   1 prompt").unwrap();
}

/// 4P14: whoever was paid stands beside the amount, whichever provider the session began with. In a session of another
/// one its own models go without a name before them, and Blink's have one.
#[tokio::test(flavor = "multi_thread")]
async fn every_provider_has_its_own_amount_whoever_came_first() {
    let stage = Stage::new([]).await;
    has_plan(&stage, max());
    // It answers as Blink does, also about credits. They are not Blink's.
    let work = FakeModel::start([paid_in_credits("From work."), paid_in_credits("From work again.")]);
    let work = work.await.unwrap();
    work.route("/v1/models", Reply::json(json!({"data": [{"id": "quick", "context_length": 200_000}]})));
    let folder = stage.home.path().join("blinkcode");
    std::fs::create_dir_all(&folder).unwrap();
    let providers = json!({"providers": {"work": {"baseUrl": format!("{}/v1", work.url())}}});
    std::fs::write(folder.join("settings.json"), providers.to_string()).unwrap();
    let turn = |terminal: &Terminal, prompt: &str, answer: &str| {
        say(terminal, prompt);
        terminal.wait_for(answer).unwrap();
        terminal.wait_until("the turn to end", |screen| !screen.contains("esc stop")).unwrap();
    };
    let choose = |terminal: &Terminal, command: &str| {
        say(terminal, command);
        terminal.wait_until("the command to be taken", is_idle).unwrap();
    };

    let terminal = open(&stage, &[ASKS, &["--model", "work:quick"]].concat(), &[]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    turn(&terminal, "one", "From work.");
    say(&terminal, "/usage");
    terminal.wait_for("$0.025 at work   1 prompt").unwrap();
    terminal.press(Key::Escape).unwrap();
    terminal.wait_until("the page to go", is_idle).unwrap();
    stage.model.push(paid_in_credits("From Blink."));
    choose(&terminal, &format!("/model blink:{MODEL}"));
    turn(&terminal, "two", "From Blink.");
    say(&terminal, "/usage");
    // One number for both, and who got what behind a key.
    terminal.wait_for("$0.050 in all   2 prompts").unwrap();
    terminal.press(Key::Escape).unwrap();
    assert_eq!(leave(terminal), 0);

    // The other way round, and both together.
    stage.model.push(paid_in_credits("From Blink again."));
    let terminal = open(&stage, &[ASKS, &["--model", MODEL]].concat(), &[]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    turn(&terminal, "three", "From Blink again.");
    choose(&terminal, "/model work:quick");
    turn(&terminal, "four", "From work again.");
    say(&terminal, "/usage");
    terminal.wait_for("$0.050 in all   2 prompts").unwrap();
    terminal.wait_for("$0.10 in all").unwrap();
    terminal.type_text("d").unwrap();
    let details = terminal.wait_for("What the last 7 days cost").unwrap();
    let row = |name: &str| details.lines().find(|row| row.contains(name)).unwrap_or_default().trim_end();
    assert!(row("From your plan").ends_with("0.2 credits"), "{details}");
    assert!(row("At work").ends_with("$0.050"), "{details}");
}

/// The same for somebody who hears the screen.
#[tokio::test(flavor = "multi_thread")]
async fn plain_lines_have_the_same_numbers() {
    let stage = Stage::new([paid_in_credits("Hello.")]).await;
    has_plan(&stage, max());
    let terminal = open(&stage, &["--plain", "--permission-mode", "default"], &[]);
    terminal.wait_for("/help lists the commands").unwrap();
    terminal.type_text("hi\r").unwrap();
    terminal.wait_for("Finished").unwrap();
    terminal.type_text("/usage\r").unwrap();
    let screen = terminal.wait_for("Last 7 days: 0.1 credits").unwrap();
    for words in [
        "Paid by: Blink Max",
        "Plan credits: 38% used, 930 of 1,500 left, resets Jan 14",
        "Extra: 40 credits",
    ] {
        assert!(screen.contains(words), "{words}: {screen}");
    }
}

/// Once in the life of an installation, and not in each session. `/usage` always has it.
#[tokio::test(flavor = "multi_thread")]
async fn that_credits_pay_is_said_once_and_never_again() {
    let explained = || {
        let usage = json!({"prompt_tokens": 1, "completion_tokens": 1, "credits": 0.1, "paid_with": "plan_credits",
            "cost": 0.025, "notice": "Plan credits paid for this, because the AI balance could not."});
        let delta = json!({"content": "Hello."});
        Reply::chunks(vec![
            json!({"choices": [{"index": 0, "delta": delta, "finish_reason": "stop"}]}),
            json!({"choices": [], "usage": usage}),
        ])
    };
    let stage = Stage::new([explained(), explained(), explained()]).await;
    for is_first in [true, false, false] {
        let terminal = open(&stage, ASKS, &[]);
        say(&terminal, "hi");
        terminal.wait_for("Hello.").unwrap();
        let screen = terminal.wait_until("the turn to end", |screen| !screen.contains("esc stop")).unwrap();
        assert_eq!(screen.contains("Paid from your plan credits · /usage"), is_first, "{screen}");
        terminal.type_text("x").unwrap();
        terminal.wait_for_marked("x").unwrap();
        assert!(
            !terminal.screen().contains("Paid from"),
            "no part of the conversation: {}",
            terminal.screen()
        );
        terminal.press(Key::Ctrl('u')).unwrap();
        assert_eq!(leave(terminal), 0);
    }
}

/// A session that goes on says nothing new about who pays, also when 0.1.2 has written the long text into it.
#[tokio::test(flavor = "multi_thread")]
async fn a_session_that_goes_on_does_not_explain_prices() {
    let long = "Plan credits paid for this, because the AI balance could not. They pay 3.33 times the price.";
    let stage = Stage::new([paid_in_credits("Hello."), paid_in_credits("Again.")]).await;
    let ended = stage.run(&["-p", "hi"]).await;
    assert!(ended.stderr.contains("Paid from your plan credits"), "{}", ended.stderr);
    let mut folders = vec![stage.home.path().to_owned()];
    let mut written = 0;
    while let Some(folder) = folders.pop() {
        for path in std::fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().path()) {
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|end| end == "jsonl") {
                let text = std::fs::read_to_string(&path).unwrap();
                assert!(!text.contains("Paid from your plan"), "what is said once isn't kept: {text}");
                let last: Value = serde_json::from_str(text.lines().last().unwrap()).unwrap();
                let Some(seq) = last["seq"].as_u64() else { continue };
                let note = json!({"seq": seq + 1, "at": last["at"], "type": "notice", "text": long});
                std::fs::write(&path, format!("{text}{note}\n")).unwrap();
                written += 1;
            }
        }
    }
    assert_eq!(written, 1, "the one session");

    let terminal = open(&stage, &["--continue", "--permission-mode", "default"], &[]);
    terminal.wait_for("Hello.").unwrap();
    say(&terminal, "more");
    terminal.wait_for("Again.").unwrap();
    let screen = terminal.wait_until("the turn to end", |screen| !screen.contains("esc stop")).unwrap();
    assert!(!screen.contains("lan credits") && !screen.contains("3.33"), "{screen}");
}

/// 4P14: with nothing in the balance the credits of the plan pay, so `/model` shows credits from the start. Once an
/// answer was paid in dollars it shows dollars.
#[tokio::test(flavor = "multi_thread")]
async fn the_page_of_models_speaks_in_what_pays() {
    let stage = Stage::new([]).await;
    has_plan(&stage, max());
    stage.has_models(&[(MODEL, 200_000), ("zai/glm-5.4", 200_000)]);
    let left = json!({"data": {"remaining": 0, "plan_credits": 500}});
    stage.model.route("/api/v1/ai/credits", Reply::json(left));
    let terminal = open(&stage, ASKS, &[]);
    terminal.wait_for("Blink Pro").unwrap();
    terminal.type_text("/model ").unwrap();
    // $1 and $5 for a million tokens.
    let in_credits =
        |screen: &str| ["Credits per million", "13.33", "66.67"].iter().all(|words| screen.contains(words));
    terminal.wait_until("prices in credits", in_credits).unwrap();
    terminal.press(Key::Escape).unwrap();
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    let paid = json!({"prompt_tokens": 1_000, "completion_tokens": 100, "cost": 0.0015});
    stage.model.push(Reply::chunks(vec![
        json!({"choices": [{"index": 0, "delta": {"content": "Hello."}, "finish_reason": "stop"}]}),
        json!({"choices": [], "usage": paid}),
    ]));
    say(&terminal, "hi");
    terminal.wait_for("Hello.").unwrap();
    terminal.wait_until("the turn to end", |screen| !screen.contains("esc stop")).unwrap();
    terminal.type_text("/model ").unwrap();
    let in_dollars = |screen: &str| screen.contains("$ per million") && screen.contains("$5.00");
    terminal.wait_until("prices in dollars", in_dollars).unwrap();
    terminal.press(Key::Escape).unwrap();
    assert_eq!(leave(terminal), 0);
}
