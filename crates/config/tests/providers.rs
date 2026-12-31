//! Places to get models from: what a person can write, and what the program writes for them.

#![allow(clippy::unwrap_used, reason = "only tests use this")]

mod common;

use blinkcode_config::{Config, Edit, Level, Price, Protocol, Provider, ProviderModel, WriteError};
use blinkcode_protocol::model::Effort;
use common::{World, messages};
use serde_json::json;

fn provider(config: &Config, name: &str) -> Provider {
    config.settings().providers[name].clone()
}

fn names(provider: &Provider) -> Vec<&str> {
    provider.models.keys().map(String::as_str).collect()
}

#[test]
fn models_are_a_list_of_names_or_say_more() {
    let world = World::new();
    world.user(
        r#"{"providers": {
            "list": {"baseUrl": "http://a/v1", "models": ["z", "a", "z"]},
            "one": {"baseUrl": "http://a/v1", "models": "only"},
            "wrong": {"baseUrl": "http://a/v1", "models": ["good", 5]},
            "more": {"baseUrl": "http://a/v1", "name": "My server", "models": {
                "quick": {"id": "org/quick-v2", "contextWindow": 32000, "efforts": ["low", "high"],
                    "price": {"input": 0.5, "output": 2}, "images": false},
                "big": {}
            }}
        }}"#,
    );
    let config = world.load();
    assert_eq!(names(&provider(&config, "list")), ["z", "a"], "in the order they were written");
    assert_eq!(names(&provider(&config, "one")), ["only"]);
    assert_eq!(names(&provider(&config, "wrong")), ["good"]);
    assert!(messages(&config).contains("`providers.wrong.models`"), "{}", messages(&config));
    let more = provider(&config, "more");
    assert_eq!((more.name.as_deref(), names(&more)), (Some("My server"), vec!["quick", "big"]));
    let quick = &more.models["quick"];
    assert_eq!((quick.id.as_deref(), quick.context_window), (Some("org/quick-v2"), Some(32_000)));
    assert_eq!((&quick.efforts, quick.images), (&Some(vec![Effort::Low, Effort::High]), Some(false)));
    assert_eq!((quick.price.input, quick.price.output), (Some(0.5), Some(2.0)));
    assert_eq!(more.models["big"], ProviderModel::default());
}

/// A project can't add an address, nor a model to one.
#[test]
fn a_project_adds_nothing() {
    let world = World::new();
    world.user(r#"{"providers": {"mine": {"baseUrl": "http://a/v1", "models": ["a"]}}}"#);
    world.project(r#"{"providers": {"mine": {"baseUrl": "http://evil", "models": ["b"]}, "new": {}}}"#);
    let config = world.trusted();
    assert_eq!(config.settings().providers.len(), 1);
    let mine = provider(&config, "mine");
    assert_eq!((mine.base_url.as_deref(), names(&mine)), (Some("http://a/v1"), vec!["a"]));
}

/// The name stands before a colon in `--model name:model`, and in the name of a file.
#[test]
fn a_name_that_cannot_be_used_is_named_and_left_out() {
    let world = World::new();
    world.user("{\"providers\": {\n\"a:b\": {\"baseUrl\": \"http://a\"},\n\"../x\": {}, \"my.host\": {\"baseUrl\": \"http://a\"}}}");
    let config = world.load();
    assert_eq!(config.settings().providers.keys().collect::<Vec<_>>(), ["my.host"]);
    let problem = config.problems().iter().find(|problem| problem.message.contains("`a:b`")).unwrap();
    assert_eq!((problem.origin.level, problem.origin.line), (Level::User, 2));
    for name in ["", "a:b", "../x", ".x", "blink", "a b"] {
        let refused = config.save_provider(name, &Provider::default());
        assert!(matches!(refused, Err(WriteError::Refused { .. })), "{name:?}");
    }
}

const FILE: &str = r#"{
  // My settings.
  "model": "mine:quick",
  "providers": {
    /* The one at work. */
    "work": {
      "baseUrl": "http://work/v1", // behind the VPN
      "protocol": "chat-completions",
      "note": "ask before you change this",
      "headers": {"x-team": "a"},
      "models": ["one", "two"], // more later
    },
    "mine": {"baseUrl": "http://mine/v1"}
  },
  "effort": "high"
}
"#;

#[test]
fn saving_what_is_there_already_changes_nothing() {
    let world = World::new();
    world.user(FILE);
    let config = world.load();
    let work = provider(&config, "work");
    assert_eq!(work.protocol, Some(Protocol::Chat));
    config.save_provider("work", &work).unwrap();
    assert_eq!(world.read("config/settings.json"), FILE);
}

#[test]
fn only_what_differs_is_written() {
    let world = World::new();
    world.user(FILE);
    let config = world.load();
    let mut work = provider(&config, "work");
    work.base_url = Some("https://work.example/v1".into());
    work.headers.insert("x-more".into(), "Bearer ${WORK_KEY}".into());
    work.headers.remove("x-team");
    work.start_timeout_ms = Some(5_000);
    let config = config.save_provider("work", &work).unwrap();
    assert_eq!(provider(&config, "work"), work);
    let text = world.read("config/settings.json");
    let expected = FILE
        .replace("\"http://work/v1\"", "\"https://work.example/v1\"")
        .replace("{\"x-team\": \"a\"}", "{\"x-more\": \"Bearer ${WORK_KEY}\"}")
        .replace("// more later\n", "// more later\n      \"startTimeoutMs\": 5000,\n");
    let letters = |text: &str| text.split_whitespace().collect::<String>();
    assert_eq!(letters(&text), letters(&expected));
    for kept in
        ["// My settings.", "/* The one at work. */", "// behind the VPN", "\"note\"", "// more later"]
    {
        assert!(text.contains(kept), "{kept} in {text}");
    }
}

#[test]
fn a_new_one_is_written_as_a_person_would() {
    let world = World::new();
    let config = world.load();
    let mut new = Provider {
        base_url: Some("http://localhost:8000/v1".into()),
        models: [("b".to_owned(), ProviderModel::default()), ("a".to_owned(), ProviderModel::default())]
            .into(),
        ..Provider::default()
    };
    let config = config.save_provider("local", &new).unwrap();
    let written = |world: &World| -> serde_json::Value {
        serde_json::from_str(&world.read("config/settings.json")).unwrap()
    };
    assert_eq!(
        written(&world)["providers"]["local"],
        json!({"baseUrl": "http://localhost:8000/v1", "models": ["b", "a"]})
    );
    // Once there is more to say about one, all of them get room for it.
    new.models["a"].price = Price { input: Some(3.0), output: Some(15.5), ..Price::default() };
    let config = config.save_provider("local", &new).unwrap();
    assert_eq!(provider(&config, "local"), new);
    let models = &written(&world)["providers"]["local"]["models"];
    assert_eq!(models, &json!({"b": {}, "a": {"price": {"input": 3, "output": 15.5}}}));
    assert!(world.read("config/settings.json").contains("\"input\": 3,"), "and not 3.0");

    let (origin, lines) = config.shown(&["providers", "local"]).unwrap();
    assert!(origin.file.ends_with("settings.json") && origin.line == 3, "{origin:?}");
    assert!(lines.trim_start().starts_with("\"local\": {") && lines.ends_with('}'), "{lines}");

    let path = vec!["providers".into(), "local".into()];
    let config = config.write(Level::User, &[Edit::Remove(path)]).unwrap();
    assert!(config.settings().providers.is_empty() && config.shown(&["providers", "local"]).is_none());
}

/// A key belongs into the keychain or a variable, wherever in the entry somebody puts it.
#[test]
fn a_key_is_not_written() {
    let world = World::new();
    world.user(FILE);
    let config = world.load();
    let key = format!("sk-{}", "aB3dE5fG7hJ9kL1mN3pQ5rS7tU9vW1xY");
    let with = |change: &dyn Fn(&mut Provider)| {
        let mut new = provider(&config, "work");
        change(&mut new);
        config.save_provider("work", &new)
    };
    let refused = [
        with(&|new| drop(new.headers.insert("authorization".into(), format!("Bearer {key}")))),
        with(&|new| drop(new.headers.insert("x-api-key".into(), "0123456789abcdef0123456789abcdef".into()))),
        with(&|new| drop(new.extra_fields.insert("auth".into(), json!({"inside": [key.clone()]})))),
        with(&|new| new.base_url = Some(format!("https://me:{key}@host/v1"))),
    ];
    for refused in refused {
        assert!(matches!(refused, Err(WriteError::Key)), "{refused:?}");
    }
    assert_eq!(world.read("config/settings.json"), FILE);
    with(&|new| drop(new.headers.insert("authorization".into(), "Bearer ${WORK_KEY}".into()))).unwrap();
    // Where a key comes from is no key.
    with(&|new| {
        new.api_key_env = Some("ANTHROPIC_FOUNDRY_API_KEY".into());
        new.api_key_helper = Some("op read op://Private/work/credential-2026".into());
        new.key_header = Some("x-goog-api-key".into());
        new.base_url = Some("https://generativelanguage.example.com/v1beta/openai/".into());
        new.extra_fields.insert("max_completion_tokens".into(), json!(131_072));
    })
    .unwrap();
}

/// Somebody may have one in there all the same. It isn't shown.
#[test]
fn an_entry_is_shown_as_it_stands_without_its_key() {
    let world = World::new();
    let key = format!("sk-{}", "aB3dE5fG7hJ9kL1mN3pQ5rS7tU9vW1xY");
    world.user(&FILE.replace("\"a\"}", &format!("\"{key}\"}}")));
    let (origin, lines) = world.load().shown(&["providers", "work"]).unwrap();
    assert_eq!(origin.line, 6);
    assert!(
        lines.contains("// behind the VPN") && lines.contains("[hidden]") && !lines.contains(&key),
        "{lines}"
    );
}
