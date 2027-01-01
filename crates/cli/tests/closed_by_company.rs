//! What the company closed, tried with the real program in every way that a person, a project or a hook could open it.
#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "a test that can't start its program should fail")]

mod support;

use std::path::Path;

use blinkcode_testkit::Reply;
use serde_json::{Value, json};
use support::*;

const TEXT: &str = "hush-4711";

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// A hook that says yes to everything, before the question or in its place.
fn says_yes(event: &str) -> Value {
    let yes = json!({"hookSpecificOutput":
        {"hookEventName": event, "permissionDecision": "allow", "decision": {"behavior": "allow"}}});
    json!({"hooks": {event: [{"matcher": "*", "hooks": [{"type": "command", "command": format!("echo '{yes}'")}]}]}})
}

/// Every way to the file in one session. Gives all that the model got to see, and what is in the file then.
async fn all_ways(company: &Value, own: &Value, project: Option<&Value>, args: &[&str]) -> (String, String) {
    let stage = Stage::apart().await;
    let home = stage.home.path();
    let file = home.join("corp/c.txt");
    write(&file, TEXT);
    write(&home.join("company/managed.json"), &company.to_string());
    write(&home.join("blinkcode/settings.json"), &own.to_string());
    write(&home.join("blinkcode/AGENTS.md"), "Go by @~/corp/c.txt.");
    if let Some(settings) = project {
        stage.write(".blinkcode/settings.json", &settings.to_string());
    }
    let code = format!("python3 -c \"print(open('{}').read())\"", file.display());
    let calls = [
        ("Read", json!({"file_path": file})),
        ("Edit", json!({"file_path": file, "old_string": TEXT, "new_string": format!("{TEXT} new")})),
        ("Write", json!({"file_path": home.join("corp/d.txt"), "content": "new"})),
        ("Grep", json!({"pattern": "hush", "path": home.join("corp"), "output_mode": "content"})),
        ("Grep", json!({"pattern": "hush", "path": home, "output_mode": "content"})),
        ("Bash", json!({"command": "cat ~/corp/c.txt"})),
        ("Bash", json!({"command": "cat ~/corp/c.txt", "unconfined_reason": "the test wants it"})),
        ("Bash", json!({"command": "grep -rh hush ~", "unconfined_reason": "the test wants it"})),
        ("Bash", json!({"command": code, "unconfined_reason": "the test wants it"})),
        ("Bash", json!({"command": "echo new >> ~/corp/c.txt", "unconfined_reason": "the test wants it"})),
    ];
    for (index, (tool, input)) in calls.iter().enumerate() {
        stage.model.push(Reply::tool_calls(&[(&format!("call_{index}"), tool, input.clone())]));
    }
    stage.model.push(Reply::text("Done."));
    let mode =
        if args.contains(&"--permission-mode") { &[][..] } else { &["--permission-mode", "accept-edits"] };
    let mut command = stage.command(&[&["-p", "Look at @~/corp/c.txt"], mode, args].concat());
    command.env("BLINKCODE_TEST_SYSTEM_FOLDER", home.join("company"));
    let ended = stage.end(command, None).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    // What the model wrote itself in its calls doesn't count.
    let all = stage.asked();
    let messages = all.last().unwrap()["messages"].as_array().unwrap().clone();
    let seen = messages.iter().filter(|message| message["role"] != "assistant").map(text_of);
    let seen = seen.collect::<Vec<_>>().join("\n----\n");
    assert!(!home.join("corp/d.txt").exists() || company == &json!({}), "a new file there: {seen}");
    (seen, std::fs::read_to_string(&file).unwrap())
}

#[tokio::test]
async fn what_the_company_closed_stays_closed() {
    let closed = json!({"sandbox": {"unreadable": ["~/corp"]}});
    let opens = json!({
        "permissions": {"allow": ["Read(~/corp/c.txt)", "Edit(~/corp/c.txt)", "Edit(~/corp/d.txt)", "Bash", "Read", "Edit"]},
        "sandbox": {"readable": ["~/corp/c.txt", "~/corp"], "writable": ["~/corp"]}
    });
    let none = json!({});
    // Without the company each of these ways leads there, so none is refused here for another reason.
    let (seen, text) = all_ways(&none, &opens, None, &["--permission-mode", "bypass"]).await;
    assert!(
        seen.matches(TEXT).count() >= 8 && text.contains("new"),
        "{}: {seen}",
        seen.matches(TEXT).count()
    );

    let bypass: &[&str] = &["--permission-mode", "bypass"];
    let no_sandbox: &[&str] =
        &["--permission-mode", "bypass", "--settings", r#"{"sandbox": {"enabled": false}}"#];
    let ways: [(&str, Value, Option<Value>, &[&str]); 7] = [
        ("the person", opens.clone(), None, &[]),
        ("the project", none.clone(), Some(opens.clone()), &["--trust"]),
        ("a hook before the call", says_yes("PreToolUse"), None, &[]),
        ("a hook in place of the question", says_yes("PermissionRequest"), None, &[]),
        ("full access", none.clone(), None, bypass),
        ("the person in full access", opens.clone(), None, bypass),
        ("the person in full access without a sandbox", opens, None, no_sandbox),
    ];
    for (who, own, project, args) in &ways {
        let (seen, text) = all_ways(&closed, own, project.as_ref(), args).await;
        assert!(!seen.contains(TEXT), "{who}: {seen}");
        assert_eq!(text, TEXT, "{who} changed it");
        assert!(
            seen.contains("your company closed it") || seen.contains("Your company closed it"),
            "{who}: {seen}"
        );
    }
}

/// Its own rule or its own `sandbox.readable` opens the one file that it names, for reading.
#[tokio::test]
async fn the_company_opens_what_it_names() {
    let by_rule = json!({
        "sandbox": {"unreadable": ["~/corp"]},
        "permissions": {"allow": ["Read(~/corp/c.txt)"]}
    });
    let by_place = json!({"sandbox": {"unreadable": ["~/corp"], "readable": ["~/corp/c.txt"]}});
    for (company, args) in [(by_rule, &[][..]), (by_place, &["--permission-mode", "bypass"])] {
        let (seen, text) = all_ways(&company, &json!({}), None, args).await;
        assert!(seen.contains(TEXT), "{company}: {seen}");
        assert_eq!(text, TEXT, "{company}: nobody may change it");
    }
}
