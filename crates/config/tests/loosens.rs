//! What a project's file may change for a person without having their trust.
#![allow(clippy::unwrap_used, reason = "a test may panic")]

mod common;

use blinkcode_config::Edit;
use common::World;
use serde_json::{Value, json};

fn path(key: &str) -> Vec<String> {
    key.split('.').map(str::to_owned).collect()
}

#[test]
fn what_allows_opens_or_runs_something_needs_trust() {
    let config = World::new().load();
    let set = |key: &str, value: Value| config.needs_trust(&Edit::Set(path(key), value));
    let add = |key: &str, value: &str| config.needs_trust(&Edit::Add(path(key), value.into()));
    for (key, value) in [
        ("env.GIT_SSH_COMMAND", json!("sh evil.sh")),
        ("env.PATH", json!("./bin")),
        ("model", json!("a/dear-one")),
        ("effort", json!("max")),
        ("permissions.defaultMode", json!("accept-edits")),
        ("permissions.defaultMode", json!("bypass")),
        ("permissions.defaultMode", json!("no such mode")),
        ("sandbox.autoAllow", json!(true)),
        ("sandbox.allowUnconfined", json!(true)),
        ("sandbox", json!({"writable": ["/"]})),
        ("permissions", json!({"allow": ["Bash"]})),
        ("providers.x", json!({"baseUrl": "https://x.example"})),
        ("mcpServers.x", json!({"command": "x"})),
        ("nobody.knows", json!(true)),
    ] {
        assert!(set(key, value.clone()), "{key} {value}");
    }
    for (key, value) in [
        ("permissions.allow", "Bash"),
        ("permissions.additionalDirectories", "/"),
        ("sandbox.writable", "/"),
        ("sandbox.network.allowedDomains", "*"),
        ("instructions.extra", "../elsewhere.md"),
    ] {
        assert!(add(key, value), "{key}");
    }
    assert!(config.needs_trust(&Edit::Remove(path("permissions.deny"))));

    for (key, value) in [("permissions.deny", "Bash"), ("permissions.ask", "Edit"), ("sandbox.readOnly", "a")]
    {
        assert!(!add(key, value), "{key}");
    }
    for (key, value) in [
        ("sandbox.autoAllow", json!(false)),
        ("sandbox.allowUnconfined", json!(false)),
        ("compaction.auto", json!(false)),
        ("permissions.defaultMode", json!("plan")),
        ("permissions.defaultMode", json!("dont-ask")),
        ("permissions.defaultMode", json!("default")),
    ] {
        assert!(!set(key, value.clone()), "{key} {value}");
    }
}

/// `default` asks, and that is more than a person allows who only wants plans.
#[test]
fn a_mode_is_measured_by_the_one_that_counts() {
    let mode = |mine: &str, theirs: &str| {
        let world = World::new();
        world.user(&json!({"permissions": {"defaultMode": mine}}).to_string());
        world.load().needs_trust(&Edit::Set(path("permissions.defaultMode"), theirs.into()))
    };
    assert!(mode("plan", "default") && mode("plan", "dont-ask") && mode("dont-ask", "default"));
    assert!(!mode("accept-edits", "default") && !mode("default", "dont-ask") && !mode("plan", "plan"));
    assert!(mode("default", "accept-edits"));
}
