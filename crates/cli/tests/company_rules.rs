//! The company's rules from an address: fetched before anything starts, and for how long they hold
//! when the network is gone.
#![allow(clippy::unwrap_used, reason = "a test that can't start its program should fail")]

mod support;

use std::{path::PathBuf, time::SystemTime};

use blinkcode_testkit::{FakeModel, Reply};
use serde_json::{Value, json};
use support::*;

const HOUR: i64 = 60 * 60 * 1000;

struct Office {
    stage: Stage,
    server: Option<FakeModel>,
    url: String,
}

impl Office {
    /// A company whose own file only names the address, and says how long its rules hold.
    async fn new(rules: Reply, hours: u64) -> Self {
        let stage = Stage::new((0..9).map(|_| Reply::text("Hello."))).await;
        let server = FakeModel::start([]).await.unwrap();
        server.route("/rules.json", rules);
        let url = format!("{}/rules.json", server.url());
        let company = stage.home.path().join("company");
        std::fs::create_dir_all(&company).unwrap();
        let named = json!({"policy": {"rulesFrom": url, "offlineHours": hours}});
        std::fs::write(company.join("managed.json"), named.to_string()).unwrap();
        Self { stage, server: Some(server), url }
    }

    async fn run(&self, args: &[&str]) -> Ended {
        let mut command = self.stage.command(args);
        command.env("BLINKCODE_TEST_SYSTEM_FOLDER", self.stage.home.path().join("company"));
        self.stage.end(command, None).await
    }

    fn kept(&self) -> PathBuf {
        self.stage.home.path().join("blinkcode/data/company-rules.json")
    }

    /// As if the rules had come that long ago, and nobody had tried since.
    fn hours_pass(&self, hours: i64) {
        self.change(|kept| {
            kept["fetched_at"] = (kept["fetched_at"].as_i64().unwrap() - hours * HOUR).into();
            kept["failed"] = Value::Null;
        });
    }

    fn change(&self, change: impl Fn(&mut Value)) {
        let mut book: Value = serde_json::from_str(&std::fs::read_to_string(self.kept()).unwrap()).unwrap();
        change(&mut book[&self.url]);
        std::fs::write(self.kept(), book.to_string()).unwrap();
    }

    fn asked(&self) -> usize {
        self.server.as_ref().unwrap().requests().len()
    }
}

fn rules(refused: &str) -> Reply {
    Reply::json(json!({"policy": {"deniedModels": [refused]}}))
}

const OLD: [&str; 4] = ["-p", "hi", "--model", "a/old"];

/// F-0190: the rules count from the first start on, and without a network until their time is over.
/// The person reads until when. Then nothing starts.
#[tokio::test]
async fn rules_from_the_companys_server_hold_for_a_time_without_it() {
    let mut office = Office::new(rules("a/old"), 5).await;
    let refused = office.run(&OLD).await;
    assert_eq!(refused.code, Some(2), "{}", refused.stderr);
    assert!(
        refused.stderr.contains(&format!("refused by your company, {}", office.url)),
        "{}",
        refused.stderr
    );
    let fine = office.run(&["-p", "hi"]).await;
    assert_eq!((fine.code, fine.stderr.contains("company")), (Some(0), false), "{}", fine.stderr);
    assert_eq!(office.asked(), 1, "fresh rules aren't fetched again");
    let doctor = office.run(&["doctor"]).await;
    for said in [format!("more rules from {}", office.url), "none of these models: a/old".into()] {
        assert!(doctor.stdout.contains(&said), "{said} in {}", doctor.stdout);
    }

    // After an hour they are, and a new rule counts at once.
    office.hours_pass(2);
    office.server.as_ref().unwrap().route("/rules.json", rules("a/other"));
    assert_eq!(office.run(&OLD).await.code, Some(0));
    assert_eq!(office.run(&["-p", "hi", "--model", "a/other"]).await.code, Some(2));

    office.server = None;
    office.hours_pass(2);
    let without = office.run(&["-p", "hi"]).await;
    assert_eq!(without.code, Some(0), "{}", without.stderr);
    assert!(
        without.stderr.contains("can't be fetched now") && without.stderr.contains(" until "),
        "{}",
        without.stderr
    );
    assert_eq!(office.run(&["-p", "hi", "--model", "a/other"]).await.code, Some(2), "they still hold");

    office.hours_pass(4);
    let over = office.run(&["-p", "hi"]).await;
    assert_eq!(over.code, Some(2), "{}", over.stderr);
    for said in ["they hold 5 hours", "doesn't start without your company's rules"] {
        assert!(over.stderr.contains(said), "{said} in {}", over.stderr);
    }
    let doctor = office.run(&["doctor"]).await;
    assert!(doctor.stdout.contains("they hold 5 hours"), "{}", doctor.stdout);
}

/// F-0190: before the rules came once nothing starts, whatever else the address says.
#[tokio::test]
async fn nothing_starts_before_the_rules_came() {
    let page = || Reply::json(json!("<html>Please sign in to the hotel's network</html>"));
    for (what, answer, why) in [
        ("an error", Reply::error(404, json!({})), "404"),
        ("something else", page(), "what came are no rules"),
        ("half of it", Reply::json(json!({"policy": {"deniedModels": 5}})), "what came are no rules"),
    ] {
        let office = Office::new(answer, 5).await;
        let ended = office.run(&["-p", "hi"]).await;
        assert_eq!(ended.code, Some(2), "{what}: {}", ended.stderr);
        assert!(ended.stderr.contains(why) && ended.stderr.contains(&office.url), "{what}: {}", ended.stderr);
        assert!(!office.stage.model.requests().iter().any(|request| request.method == "POST"), "{what}");
    }
    // Rules that came before aren't replaced by a sign-in page.
    let office = Office::new(rules("a/old"), 5).await;
    assert_eq!(office.run(&OLD).await.code, Some(2));
    office.hours_pass(2);
    office.server.as_ref().unwrap().route("/rules.json", page());
    let ended = office.run(&OLD).await;
    assert_eq!(ended.code, Some(2));
    assert!(ended.stderr.contains("refused by your company"), "{}", ended.stderr);
}

/// F-0190: whoever sets the clock back doesn't get more time.
#[tokio::test]
async fn a_clock_that_was_set_back_wins_no_time() {
    let mut office = Office::new(rules("a/old"), 5).await;
    assert_eq!(office.run(&["-p", "hi"]).await.code, Some(0));
    office.server = None;
    // The computer had shown tomorrow's time already.
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_millis() as i64;
    office.change(|kept| kept["seen_at"] = (now + 24 * HOUR).into());
    let ended = office.run(&["-p", "hi"]).await;
    assert_eq!(ended.code, Some(2), "{}", ended.stderr);
    assert!(ended.stderr.contains("clock of this computer is behind"), "{}", ended.stderr);
}

/// Rules can't come over a way on which somebody could change them.
#[tokio::test]
async fn an_address_without_https_is_refused() {
    let office = Office::new(rules("a/old"), 5).await;
    let file = office.stage.home.path().join("company/managed.json");
    std::fs::write(&file, r#"{"policy": {"rulesFrom": "http://rules.example/r.json?key=abc"}}"#).unwrap();
    let ended = office.run(&["-p", "hi"]).await;
    assert_eq!(ended.code, Some(2), "{}", ended.stderr);
    assert!(ended.stderr.contains("with https") && !ended.stderr.contains("key=abc"), "{}", ended.stderr);
}

/// Whether `touch made` ran, with these settings of the company, the person and the project.
#[cfg(unix)]
async fn is_made(company: &Value, own: &Value, project: Option<&Value>, args: &[&str]) -> (bool, Ended) {
    let touch = Reply::tool_calls(&[("c1", "Bash", json!({"command": "touch made"}))]);
    let stage = Stage::new([touch, Reply::text("ok")]).await;
    let home = stage.home.path();
    for (folder, settings) in [("company/managed.json", company), ("blinkcode/settings.json", own)] {
        let file = home.join(folder);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, settings.to_string()).unwrap();
    }
    if let Some(settings) = project {
        stage.write(".blinkcode/settings.json", &settings.to_string());
    }
    let mode = if args.contains(&"--permission-mode") { &[][..] } else { &["--permission-mode", "default"] };
    let mut command = stage.command(&[&["-p", "go"], mode, args].concat());
    command.env("BLINKCODE_TEST_SYSTEM_FOLDER", home.join("company"));
    let ended = stage.end(command, None).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    (stage.project.path().join("made").exists(), ended)
}

#[cfg(unix)]
fn allows() -> Value {
    json!({"permissions": {"allow": ["Bash(touch *)"]}})
}

/// A hook that says yes to every command, before the question or in its place.
#[cfg(unix)]
fn says_yes(event: &str) -> Value {
    let yes = json!({"hookSpecificOutput":
        {"permissionDecision": "allow", "decision": {"behavior": "allow"}}});
    json!({"hooks": {event: [{"matcher": "Bash", "hooks": [{"command": format!("echo '{yes}'")}]}]}})
}

/// Where only the company's rules allow anything, nobody else gets a rule in by another way. Each of
/// them lets the command run without that.
#[cfg(unix)]
#[tokio::test]
async fn only_the_companys_rules_allow_wherever_others_stand() {
    let (none, only) = (json!({}), json!({"policy": {"companyRulesOnly": true}}));
    let inline = allows().to_string();
    let ways: [(&str, Value, Option<Value>, &[&str]); 7] = [
        ("the person's settings", allows(), None, &[]),
        ("the project's settings", none.clone(), Some(allows()), &["--trust"]),
        ("--allowed-tools", none.clone(), None, &["--allowed-tools", "Bash(touch *)"]),
        ("--settings", none.clone(), None, &["--settings", &inline]),
        ("a hook before the call", says_yes("PreToolUse"), None, &[]),
        ("a hook in place of the question", says_yes("PermissionRequest"), None, &[]),
        ("a hook of the project", none.clone(), Some(says_yes("PreToolUse")), &["--trust"]),
    ];
    for (way, own, project, args) in &ways {
        for (company, wanted) in [(&none, true), (&only, false)] {
            let (made, ended) = is_made(company, own, project.as_ref(), args).await;
            assert_eq!(made, wanted, "{way} with {company}: {}{}", ended.stdout, ended.stderr);
            let is_told =
                ended.stderr.contains("because your company lets only its own rules allow anything");
            assert_eq!(is_told, !wanted && way.contains("hook"), "{way} with {company}: {}", ended.stderr);
        }
    }
}

/// Its own rules and hooks do count then, and so does what a mode lets run, unless it refuses the mode.
#[cfg(unix)]
#[tokio::test]
async fn the_companys_own_yes_and_the_modes_still_count() {
    let with = |mut company: Value, denied: &[&str]| {
        company["policy"] = json!({"companyRulesOnly": true, "deniedModes": denied});
        company
    };
    let none = json!({});
    for company in [allows(), says_yes("PreToolUse"), says_yes("PermissionRequest")] {
        let (made, ended) = is_made(&with(company.clone(), &[]), &none, None, &[]).await;
        assert!(made, "{company}: {}", ended.stderr);
    }
    for mode in ["acceptEdits", "bypass"] {
        let (made, ended) = is_made(&with(json!({}), &[]), &none, None, &["--permission-mode", mode]).await;
        assert!(made, "{mode}: {}", ended.stderr);
    }
}
