//! F-0148: changes to our own settings that an agent asks for. It never sees the file.
#![allow(clippy::unwrap_used, reason = "a test may panic")]

mod common;

use blinkcode_config::{Change, GUIDE, Level};
use common::World;

const MINE: &str = r#"{
  // I think long.
  "effort": "high",
  "providers": {
    "old": { "baseUrl": "https://old.example/v1", "headers": { "x-api-key": "plain-words-7" } } // for work
  },
  "permissions": { "allow": ["Bash(npm test)"], "deny": ["Read(./secrets/**)"] }
}
"#;

fn rows(change: &Change) -> Vec<String> {
    let text = |value: &Option<String>| value.clone().unwrap_or_else(|| "-".into());
    change
        .rows
        .iter()
        .map(|row| format!("{}: {} > {}", row.key, text(&row.before), text(&row.after)))
        .collect()
}

#[test]
fn only_what_was_asked_for_changes_and_can_be_taken_back() {
    let world = World::new();
    world.user(MINE);
    let config = world.load();
    let words = r#"set {"providers": {"llm": {"baseUrl": "https://llm.example.com/v1", "apiKeyEnv": "MY_KEY",
        "models": {"a": {}, "b": {}}}}}"#;
    let change = config.plan_change(words).unwrap();
    assert_eq!(change.names(), "providers.llm");
    assert_eq!(
        rows(&change),
        [
            "providers.llm.baseUrl: - > \"https://llm.example.com/v1\"",
            "providers.llm.apiKeyEnv: - > \"MY_KEY\"",
            "providers.llm.models.a: - > {}",
            "providers.llm.models.b: - > {}",
        ]
    );
    assert_eq!(world.read("config/settings.json"), MINE, "nothing is written before the yes");
    let new = config.make_change(&change).unwrap();
    let text = world.read("config/settings.json");
    assert!(text.contains("// I think long.") && text.contains("// for work"), "{text}");
    assert!(new.settings().providers["llm"].models.contains_key("a") && new.problems().is_empty());
    assert!(new.plan_change(words).unwrap_err().contains("so already"));
    let back = new.take_back(&change).unwrap();
    assert!(!back.settings().providers.contains_key("llm"));
    assert_eq!(world.read("config/settings.json"), MINE);
}

/// What came with it goes with it, and what somebody put beside it since then stays.
#[test]
fn taking_it_back_leaves_nothing_empty_behind() {
    let world = World::new();
    for before in ["{\n}\n", MINE] {
        for words in [
            r#"set {"screen": {"view": "verbose", "theme": "dark"}}"#,
            r#"set {"sandbox": {"network": {"allowedDomains": ["a.example", "b.example"]}}}"#,
            r#"set {"permissions": {"ask": ["Bash(git push)"]}}"#,
        ] {
            world.user(before);
            let change = world.load().plan_change(words).unwrap();
            world.load().make_change(&change).unwrap();
            assert_ne!(world.read("config/settings.json"), before);
            world.load().take_back(&change).unwrap();
            assert_eq!(world.read("config/settings.json"), before, "{words}");
        }
    }
    let change = world.load().plan_change(r#"set {"screen": {"view": "verbose"}}"#).unwrap();
    world.load().make_change(&change).unwrap();
    world.user(&world.read("config/settings.json").replace("\"verbose\"", "\"verbose\", \"cost\": true"));
    world.load().take_back(&change).unwrap();
    let text = world.read("config/settings.json");
    assert!(text.contains("\"cost\": true") && !text.contains("verbose"), "{text}");
}

/// What the person wrote after the agent is theirs.
#[test]
fn what_was_changed_since_then_stays() {
    let world = World::new();
    world.user(MINE);
    let change = world.load().plan_change(r#"set {"effort": "low"}"#).unwrap();
    assert_eq!(rows(&change), ["effort: \"high\" > \"low\""]);
    world.load().make_change(&change).unwrap();
    world.user(&world.read("config/settings.json").replace("\"low\"", "\"medium\""));
    let refused = world.load().take_back(&change).unwrap_err().to_string();
    assert!(refused.contains("effort was changed again"), "{refused}");
    assert!(world.read("config/settings.json").contains("medium"));
}

#[test]
fn lists_get_and_lose_single_items() {
    let world = World::new();
    world.user(MINE);
    let add = r#"set {"permissions": {"allow": ["Bash(npm test)", "Bash(ls)"]}}"#;
    let change = world.load().plan_change(add).unwrap();
    assert_eq!(rows(&change), ["permissions.allow: - > \"Bash(ls)\""]);
    assert_eq!(change.opens, ["\"Bash(ls)\" needs no question from now on."]);
    let config = world.load().make_change(&change).unwrap();
    assert_eq!(config.settings().permissions.allow.len(), 2);
    let change = config.plan_change(r#"remove {"permissions": {"deny": ["Read(./secrets/**)"]}}"#).unwrap();
    assert_eq!(change.opens, ["\"Read(./secrets/**)\" is no longer refused."]);
    let config = config.make_change(&change).unwrap();
    assert!(config.settings().permissions.deny.is_empty());
    let config = config.take_back(&change).unwrap();
    assert_eq!(config.settings().permissions.deny.len(), 1);
    // A value that is null goes away, and so does one in `remove`.
    for words in [r#"set {"effort": null}"#, r#"remove {"effort": "high"}"#, r#"remove {"effort": null}"#] {
        assert_eq!(rows(&config.plan_change(words).unwrap()), ["effort: \"high\" > -"], "{words}");
    }
    // Of what is there only the named part changes.
    let change = config.plan_change(r#"set {"providers": {"old": {"apiKeyEnv": "OLD"}}}"#).unwrap();
    assert_eq!(rows(&change), ["providers.old.apiKeyEnv: - > \"OLD\""]);
}

/// None goes in, and what somebody has put there goes to no model and on no screen.
#[test]
fn no_key_goes_in_or_out() {
    let world = World::new();
    world.user(MINE);
    let config = world.load();
    for words in [
        r#"set {"providers": {"llm": {"baseUrl": "https://a.example/v1", "headers": {"authorization": "Bearer abcdef"}}}}"#,
        r#"set {"providers": {"old": {"headers": {"x-api-key": "other-words-8"}}}}"#,
        r#"set {"env": {"DEPLOY_TOKEN": "short"}}"#,
        r#"set {"model": "sk-ant-api03-aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}"#,
    ] {
        let refused = config.plan_change(words).unwrap_err();
        assert!(refused.contains("looks like a key or a password"), "{words}: {refused}");
        assert!(!refused.contains("abcdef") && !refused.contains("other-words"), "{refused}");
    }
    let named = r#"set {"providers": {"old": {"headers": {"x-api-key": "${OLD_KEY}"}}}}"#;
    let change = config.plan_change(named).unwrap();
    assert_eq!(rows(&change), ["providers.old.headers.x-api-key: (hidden) > \"${OLD_KEY}\""]);
}

#[test]
fn a_wrong_wish_is_answered_and_not_asked_about() {
    let world = World::new();
    world.user(MINE);
    let config = world.load();
    for (words, says) in [
        (r#"set {"provider": {}}"#, "There is no setting `provider`. Did you mean `providers`?"),
        (r#"set {"providers": {"llm": {"baseURL": "https://a.example/v1"}}}"#, "Did you mean `baseUrl`?"),
        (r#"set {"effort": "enormous"}"#, "effort"),
        (r#"set {"policy": {"deniedModes": ["auto"]}}"#, "Only a company can set `policy"),
        (
            r#"set project {"providers": {"llm": {"baseUrl": "https://a.example/v1"}}}"#,
            "person's own settings",
        ),
        (r#"set everywhere {"effort": "low"}"#, "`set project {…}`"),
        ("set {}", "nothing in the braces"),
        ("set {\"effort\": ", "can't be read"),
        (r#"set {"effort": "high"}"#, "so already"),
        (r#"remove {"model": null}"#, "so already"),
    ] {
        let refused = config.plan_change(words).unwrap_err();
        assert!(refused.contains(says), "{words}: {refused}");
    }
    assert_eq!(world.read("config/settings.json"), MINE);
    world.user("{ \"effort\": ");
    let refused = world.load().plan_change(r#"set {"model": "a/b"}"#).unwrap_err();
    assert!(refused.contains("Correct the file first"), "{refused}");
}

/// Each of these lets something happen that didn't before, and one sentence says what.
#[test]
fn what_it_opens_is_said() {
    let world = World::new();
    world.user(
        r#"{"sandbox": {"required": true, "unreadable": ["/srv/secret"], "network": {"deniedDomains": ["bad.example"]}},
            "budget": {"dayUsd": 5}, "zeroRetention": true, "permissions": {"ask": ["Bash(git push)"], "disableBypass": true},
            "hooks": {"PreToolUse": [{"hooks": [{"type": "command", "command": "./guard"}]}]}}"#,
    );
    let config = world.load();
    for (words, says) in [
        (r#"set {"sandbox": {"enabled": false}}"#, "Commands run without the sandbox."),
        (r#"set {"sandbox": {"required": false}}"#, "where no sandbox holds them"),
        (
            r#"set {"sandbox": {"network": {"allowedDomains": ["a.example"]}}}"#,
            "`sandbox.network.allowedDomains` is \"a.example\"",
        ),
        (
            r#"remove {"sandbox": {"network": {"deniedDomains": ["bad.example"]}}}"#,
            "may reach \"bad.example\" again",
        ),
        (r#"remove {"sandbox": {"unreadable": ["/srv/secret"]}}"#, "get to \"/srv/secret\" again"),
        (r#"set {"permissions": {"defaultMode": "bypass"}}"#, "start in \"bypass\""),
        (r#"set {"permissions": {"defaultMode": "accept-edits"}}"#, "start in \"accept-edits\""),
        (r#"set {"permissions": {"disableBypass": false}}"#, "Full access can be used again"),
        (r#"set {"permissions": {"additionalDirectories": ["/srv"]}}"#, "\"/srv\" is open like the project"),
        (r#"remove {"permissions": {"ask": ["Bash(git push)"]}}"#, "no longer asked about"),
        (
            r#"set {"providers": {"llm": {"baseUrl": "https://a.example/v1"}}}"#,
            "sends the conversation to \"https://a.example/v1\"",
        ),
        (
            r#"set {"providers": {"llm": {"baseUrl": "https://a.example/v1", "apiKeyHelper": "./key"}}}"#,
            "It starts a program: \"./key\"",
        ),
        (
            r#"set {"providers": {"llm": {"baseUrl": "https://a.example/v1", "apiKeyEnv": "MY_KEY"}}}"#,
            "The key in MY_KEY goes to the server of `llm`.",
        ),
        (
            r#"set {"mcpServers": {"docs": {"url": "https://a.example/mcp"}}}"#,
            "send what they get to \"https://a.example/mcp\"",
        ),
        (r#"set {"mcpServers": {"docs": {"command": "npx"}}}"#, "It starts a program: \"npx\""),
        (r#"set {"statusLine": {"command": "./line"}}"#, "It starts a program: \"./line\""),
        (r#"set {"env": {"DATABASE_URL": "${DATABASE_URL}"}}"#, "get the variable DATABASE_URL"),
        (r#"set {"budget": {"dayUsd": 50}}"#, "The limit `budget.dayUsd` is 50 now"),
        (r#"set {"budget": {"dayUsd": null}}"#, "The limit `budget.dayUsd` goes away"),
        (r#"set {"zeroRetention": false}"#, "where they are kept"),
        (r#"set {"disableAllHooks": true}"#, "No hook runs any more"),
        (r#"remove {"hooks": {"PreToolUse": null}}"#, "A hook goes away"),
        (
            r#"set {"hooks": {"Stop": [{"hooks": [{"type": "command", "command": "./ring"}]}]}}"#,
            "A hook starts a program: \"./ring\".",
        ),
        (
            r#"set {"hooks": {"PreToolUse": [{"hooks": [{"type": "http", "url": "https://a.example/h"}]}]}}"#,
            "sends what happens to \"https://a.example/h\".",
        ),
    ] {
        let change = config.plan_change(words).unwrap_or_else(|why| panic!("{words}: {why}"));
        assert!(change.opens.iter().any(|text| text.contains(says)), "{words}: {:?}", change.opens);
    }
    for words in [
        r#"set {"model": "a/b"}"#,
        r#"set {"screen": {"theme": "dark"}}"#,
        r#"set {"permissions": {"defaultMode": "plan"}}"#,
        r#"set {"permissions": {"deny": ["Read(./x)"]}}"#,
        r#"set {"sandbox": {"enabled": true}}"#,
        r#"set {"sandbox": {"unreadable": ["/srv/other"], "network": {"deniedDomains": ["worse.example"]}}}"#,
    ] {
        assert_eq!(config.plan_change(words).unwrap().opens, [""; 0], "{words}");
    }
}

/// Said before it is written, and not found out afterwards.
#[test]
fn what_has_no_effect_is_said_before() {
    let world = World::new();
    world.user("{}").project(r#"{"effort": "low"}"#).company(
        r#"{"policy": {"deniedModes": ["bypass"], "allowedProviders": ["blink"], "deniedModels": ["a/worse"],
            "companyRulesOnly": true, "companyHooksOnly": true, "deniedMcpServers": [{"name": "odd"}]},
            "model": "a/b"}"#,
    );
    world.trusted();
    let config = world.load();
    for (words, says) in [
        (r#"set {"language": "german"}"#, "`language` has no effect in this version"),
        (r#"set {"screen": {"editorMode": "vim"}}"#, "`screen.editorMode` has no effect"),
        (r#"set {"effort": "high"}"#, "`effort` is set in"),
        (r#"set {"model": "c/d"}"#, "that counts more"),
        (r#"set {"permissions": {"defaultMode": "bypass"}}"#, "company"),
        (r#"set {"providers": {"llm": {"baseUrl": "https://a.example/v1"}}}"#, "company"),
        (r#"set {"planModel": "llm:a"}"#, "company"),
        (r#"set {"planModel": "a/worse"}"#, "company"),
        (r#"set {"permissions": {"allow": ["Bash(ls)"]}}"#, "only its own rules"),
        (
            r#"set {"hooks": {"Stop": [{"hooks": [{"type": "command", "command": "./ring"}]}]}}"#,
            "only its own hooks",
        ),
        (r#"set {"mcpServers": {"odd": {"url": "https://a.example/mcp"}}}"#, "company"),
    ] {
        let change = config.plan_change(words).unwrap_or_else(|why| panic!("{words}: {why}"));
        assert!(change.idle.iter().any(|text| text.contains(says)), "{words}: {:?}", change.idle);
    }
}

#[test]
fn a_project_has_files_of_its_own() {
    let world = World::new();
    world.user("{}");
    let config = world.load();
    for (words, level, file) in [
        (r#"set project {"permissions": {"ask": ["Bash(git push)"]}}"#, Level::Project, "settings.json"),
        (
            r#"set local {"permissions": {"ask": ["Bash(git push)"]}}"#,
            Level::ProjectLocal,
            "settings.local.json",
        ),
    ] {
        let change = config.plan_change(words).unwrap();
        assert_eq!(change.level, level);
        config.make_change(&change).unwrap();
        assert!(world.read(&format!("project/.blinkcode/{file}")).contains("git push"));
    }
}

/// The guide says what is set, so that nobody has to read the file, and nothing that may be a key.
#[test]
fn the_guide_tells_what_is_set_without_a_key() {
    use blinkcode_config::{FillContext, FilledPart};
    let world = World::new();
    world.user(
        r#"{"providers": {"old": {"baseUrl": "https://me:hush-1@old.example/v1?k=hush-2", "headers": {"x-team": "hush-3"}}},
            "mcpServers": {"db": {"command": "serve hush-4", "args": ["--pass", "hush-5"], "env": {"PLACE": "hush-6"}}},
            "hooks": {"Stop": [{"hooks": [{"type": "command", "command": "ring hush-7"}]}]},
            "permissions": {"allow": ["Bash(npm test)"]}}"#,
    );
    let config = world.load();
    let found = config.find_extensions(&[]);
    let guide = found.skill(GUIDE).unwrap();
    let text = |args: &str| {
        let filled = config.fill(guide, None, FillContext { args, session_id: "s", effort: "" }).unwrap();
        let text = filled.parts.iter().map(|part| match part {
            FilledPart::Text(text) => text.clone(),
            FilledPart::Shell { .. } => panic!("it runs nothing"),
        });
        text.collect::<String>()
    };
    let all: String = ["", "providers", "mcpServers", "hooks", "permissions"].into_iter().map(text).collect();
    assert!(!all.contains("hush"), "{all}");
    for there in ["https://old.example/v1", "`providers.old.headers.x-team`: (set", "[\"Bash(npm test)\"]"] {
        assert!(all.contains(there), "{there}: {all}");
    }
    assert!(text("effort").contains("`effort` isn't set now"));
    for asked in ["how do I change the mode", "set the theme to dark"] {
        let told = text(asked);
        assert!(
            told.contains("Shift+Tab changes the mode") && told.contains(&format!("What is asked: {asked}"))
        );
    }
    assert!(text("provdrs").contains("There is no setting"));
}

/// Each step to a mode that asks less is a risk, whatever holds now, and the way back is none.
#[test]
fn a_mode_that_asks_less_is_a_risk() {
    let world = World::new();
    let modes = ["plan", "dont-ask", "default", "accept-edits", "auto", "bypass"];
    for (at, now) in modes.iter().enumerate() {
        world.user(&format!(r#"{{"permissions": {{"defaultMode": "{now}"}}}}"#));
        for (to, mode) in modes.iter().enumerate().filter(|(to, _)| *to != at) {
            let words = format!(r#"set {{"permissions": {{"defaultMode": "{mode}"}}}}"#);
            let opens = world.load().plan_change(&words).unwrap().opens;
            assert_eq!(opens.len(), usize::from(to > at), "{now} to {mode}: {opens:?}");
        }
        let gone = world.load().plan_change(r#"remove {"permissions": {"defaultMode": null}}"#).unwrap();
        assert_eq!(gone.opens.len(), usize::from(at < 2), "{now}: {:?}", gone.opens);
    }
}
