//! `blinkcode models` with several providers.

#![allow(clippy::unwrap_used, reason = "a test that can't start its program should fail")]

mod support;

use blinkcode_testkit::{FakeModel, Reply};
use serde_json::{Value, json};
use support::*;

const OTHER_KEY: &str = "sk-other-0123456789";

fn settings(stage: &Stage, value: &Value) {
    let path = stage.home.path().join("blinkcode/settings.json");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, value.to_string()).unwrap();
}

fn listed(ended: &Ended) -> Vec<String> {
    ended.stdout.lines().map(|line| line.split_whitespace().next().unwrap().to_owned()).collect()
}

/// F-0075
#[tokio::test]
async fn only_models_with_a_key_are_listed_each_with_its_window_and_price() {
    let stage = Stage::new([]).await;
    let row = |id: &str, more: Value| {
        let mut row = json!({"id": id, "context_window": 1_000_000, "supported_parameters": ["tools"],
            "prices": [{"unit": "input_token", "per": 1_000_000, "usd": 0.25},
                       {"unit": "output_token", "per": 1_000_000, "usd": 1.5}]});
        row.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        row
    };
    let rows = [
        row("a/good", json!({})),
        row("a/no-tools", json!({"supported_parameters": []})),
        row("a/other-plan", json!({"callable": false, "callable_reason": "needs a plan"})),
        row("a/ended", json!({"deprecated_at": 1_000})),
    ];
    stage.model.route("/api/v1/ai/models", Reply::json(json!({"data": rows})));
    let other = FakeModel::start([]).await.unwrap();
    other.route("/v1/models", Reply::json(json!({"data": [{"id": "gpt-x", "context_length": 128_000}]})));
    let place = |variable: &str| json!({"baseUrl": format!("{}/v1", other.url()), "apiKeyEnv": variable});
    settings(&stage, &json!({"providers": {"openai": place("OTHER_KEY"), "nokey": place("NOT_SET")}}));

    let run = async |args: &[&str], signed_in: bool| {
        let mut command = stage.command(args);
        command.env("OTHER_KEY", OTHER_KEY);
        if !signed_in {
            command.env_remove("BLINK_API_KEY");
        }
        stage.end(command, None).await
    };
    let ended = run(&["models"], true).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    assert_eq!(listed(&ended), ["a/good", "openai:gpt-x"]);
    let first = ended.stdout.lines().next().unwrap();
    assert!(first.contains("1M") && first.contains("$0.25 in, $1.50 out"), "{first}");
    assert!(ended.stdout.lines().nth(1).unwrap().contains("128k"), "{}", ended.stdout);

    let ended = run(&["models", "--json"], false).await;
    let all: Value = serde_json::from_str(&ended.stdout).unwrap();
    let models = all["models"].as_array().unwrap();
    assert_eq!(models.len(), 1, "without a sign-in Blink's are not there: {all}");
    assert_eq!(
        (&models[0]["model"], &models[0]["context_window"]),
        (&json!("openai:gpt-x"), &json!(128_000))
    );
    assert!(!ended.stdout.contains(OTHER_KEY));

    // Each provider got its own key and no other.
    for (server, key) in [(&stage.model, KEY), (&other, OTHER_KEY)] {
        let keys: Vec<_> = server
            .requests()
            .into_iter()
            .filter_map(|request| request.header("authorization").map(str::to_owned))
            .collect();
        assert!(!keys.is_empty() && keys.iter().all(|sent| *sent == format!("Bearer {key}")), "{keys:?}");
    }
}

#[tokio::test]
async fn a_refused_key_is_named_and_nobody_signed_in_is_told_how() {
    let stage = Stage::new([]).await;
    let mut signed_out = stage.command(&["models"]);
    signed_out.env_remove("BLINK_API_KEY");
    let ended = stage.end(signed_out, None).await;
    assert_eq!((ended.code, ended.stdout.as_str()), (Some(3), ""));
    assert!(ended.stderr.contains("blinkcode login"), "{}", ended.stderr);

    let other = FakeModel::start([]).await.unwrap();
    other.route("/v1/models", Reply::error(401, json!({"error": {"message": "bad key"}})));
    let place = json!({"baseUrl": format!("{}/v1", other.url()), "apiKeyEnv": "OTHER_KEY"});
    settings(&stage, &json!({"providers": {"openai": place}}));
    let mut command = stage.command(&["models"]);
    command.env("OTHER_KEY", OTHER_KEY);
    let ended = stage.end(command, None).await;
    assert_eq!((ended.code, listed(&ended)), (Some(0), vec![MODEL.to_owned()]), "{}", ended.stderr);
    assert!(ended.stderr.contains("OpenAI, 401"), "{}", ended.stderr);
    assert!(!ended.stderr.contains(OTHER_KEY));
}

#[tokio::test]
async fn without_a_network_the_known_models_are_listed_and_it_is_said() {
    let stage = Stage::new([]).await;
    assert_eq!(stage.run(&["models"]).await.code, Some(0));
    let nobody = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
    let mut command = stage.command(&["models"]);
    command.env("BLINK_APIS_URL", format!("http://{nobody}"));
    let ended = stage.end(command, None).await;
    assert_eq!((ended.code, listed(&ended)), (Some(0), vec![MODEL.to_owned()]), "{}", ended.stderr);
    assert!(ended.stderr.contains(&nobody.to_string()), "{}", ended.stderr);
}
