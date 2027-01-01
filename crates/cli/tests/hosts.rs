//! Hosts that commands reach, with the real program: what a yes opens, and what the settings say meanwhile. The
//! names end in `.test`, which nobody has, so an open host shows in what isn't refused.
#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "a test may stop at the first surprise")]

mod support;

use std::process::Stdio;

use blinkcode_testkit::Reply;
use serde_json::{Value, json};
use support::{calls::results, *};

const TALK: &[&str] = &["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--trust"];
const REFUSED: &str = "The sandbox, not the server, kept it from reaching fonts.test.";

/// The host stands in a script, so nobody knows of it before it runs.
async fn stage() -> Stage {
    let stage = Stage::apart().await;
    stage.write("fetch.sh", "echo run >> runs\ncurl -sSf -m 5 http://fonts.test/a.woff\n");
    stage
}

fn fetches(stage: &Stage) {
    stage.model.push(Reply::tool_calls(&[("c1", "Bash", json!({"command": "sh fetch.sh"}))]));
    stage.model.push(Reply::text("Done."));
}

fn set(stage: &Stage, settings: &Value) {
    let folder = stage.home.path().join("blinkcode");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("settings.json"), settings.to_string()).unwrap();
}

/// One question, which names the host. The yes opens that host and starts the command from the beginning. A no
/// starts nothing.
#[tokio::test]
async fn a_yes_to_the_host_of_a_script_runs_it_again() {
    for (answer, runs) in [("allow", 2), ("deny", 1)] {
        let stage = stage().await;
        fetches(&stage);
        let mut child =
            stage.command(&[TALK, &["--attended"]].concat()).stdin(Stdio::piped()).spawn().unwrap();
        let mut talk = Talk::with(&mut child);
        talk.say(&said("go")).await;
        let asked = talk.until("permission_requested").await;
        assert_eq!(asked["access"]["hosts"], json!(["fonts.test"]), "{asked}");
        assert!(asked["reason"].as_str().unwrap().contains("fonts.test"), "{asked}");
        assert_eq!(stage.read("runs").lines().count(), 1, "nothing starts again before the answer");
        let yes = json!({"type": "permission", "request_id": asked["request_id"], "decision": {"decision": answer}});
        talk.say(&yes.to_string()).await;
        assert_eq!(talk.either(&["result", "permission_requested"]).await["result"], "Done.");
        talk.finish().await;
        assert_eq!(ended(child).await.code, Some(0));
        assert_eq!(stage.read("runs").lines().count(), runs, "{answer}");
        let told = &results(&stage)[0];
        assert_eq!(told.contains("ran again from the beginning"), runs == 2, "{told}");
        assert_eq!(told.contains(REFUSED), runs == 1, "{told}");
    }
}

/// The settings count from the next command on, without a new session. Without a person nothing starts again, and the
/// model reads what was refused and by whom.
#[tokio::test]
async fn the_hosts_of_the_settings_count_at_once() {
    let stage = stage().await;
    set(&stage, &json!({}));
    let mut child = stage.command(TALK).stdin(Stdio::piped()).spawn().unwrap();
    let mut talk = Talk::with(&mut child);
    let open = json!({"allowedDomains": ["fonts.test"]});
    let shut = json!({"allowedDomains": ["*"], "deniedDomains": ["fonts.test"]});
    for network in [json!({}), open, shut] {
        set(&stage, &json!({"sandbox": {"network": network}}));
        fetches(&stage);
        talk.say(&said("go")).await;
        talk.until("result").await;
    }
    talk.finish().await;
    let ended = ended(child).await;
    assert!(!ended.stderr.contains("next session"), "{}", ended.stderr);
    let got = results(&stage);
    let refused: Vec<bool> = got.iter().map(|text| text.contains(REFUSED)).collect();
    assert_eq!(refused, [true, false, true], "{got:#?}");
    assert!(got[1].contains("fonts.test: could not be found."), "{}", got[1]);
    assert!(got[2].contains("deniedDomains") || got[2].contains("settings"), "{}", got[2]);
    assert_eq!(stage.read("runs").lines().count(), 3);
}

/// What a session says about a host in a script and about an address, each of which nobody could know before. A name
/// that is looked up was let through: nobody has one that ends in `.test`. Nor does anybody have this address.
async fn tries(stage: &Stage, company: &Value, args: &[&str]) -> Vec<String> {
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("managed.json"), company.to_string()).unwrap();
    stage.write("address.sh", "curl -sSf -m 5 http://203.0.113.7/a.woff\n");
    let commands = ["sh fetch.sh", "sh address.sh", "curl -sSf -m 5 http://fonts.test/a.woff"];
    for (at, command) in commands.iter().enumerate() {
        let id = format!("c{at}");
        stage.model.push(Reply::tool_calls(&[(&id, "Bash", json!({"command": command}))]));
    }
    stage.model.push(Reply::text("Done."));
    let mut command = stage.command(&[&["-p", "go", "--trust"], args].concat());
    command.env("BLINKCODE_POLICY", folder.path());
    let ended = stage.end(command, None).await;
    assert_eq!(ended.stdout, "Done.\n", "{args:?}: {}", ended.stderr);
    results(stage)
}

fn went_out(told: &str) -> bool {
    ["could not be found", "private network", "did not answer"].iter().any(|sign| told.contains(sign))
}

/// A company that wants its commands offline says so with one line. It holds in every mode, for names and for
/// addresses, and whatever the person has opened for themselves.
#[tokio::test]
async fn a_company_keeps_commands_offline_in_every_mode() {
    let opened = json!({
        "sandbox": {"network": {"allowedDomains": ["fonts.test", "203.0.113.7"]}},
        "permissions": {"allow": ["Bash(curl:*)", "Bash(network:fonts.test)", "Bash(network:203.0.113.7)"]},
    });
    let company = json!({
        "sandbox": {"allowUnconfined": false, "network": {"deniedDomains": ["*"]}},
        "permissions": {"deny": ["WebFetch", "WebSearch"]},
    });
    // Those two don't run in the sandbox, and only this takes them away.
    let fetches_pages = |stage: &Stage| {
        let tools = stage.asked()[0]["tools"].as_array().unwrap().clone();
        tools
            .iter()
            .any(|tool| ["WebFetch", "WebSearch"].map(Value::from).contains(&tool["function"]["name"]))
    };
    for mode in ["default", "acceptEdits", "plan", "auto", "dontAsk", "bypass"] {
        let stage = stage().await;
        set(&stage, &opened);
        let got = tries(&stage, &company, &["--permission-mode", mode]).await;
        assert!(got.len() == 3 && !got.iter().any(|told| went_out(told)), "{mode}: {got:#?}");
        assert!(!fetches_pages(&stage), "{mode}");
    }
    // Without that line the same commands go out, or this shows nothing. That nothing leaves the sandbox says
    // nothing about the network.
    let stage = stage().await;
    let company = json!({"sandbox": {"allowUnconfined": false}});
    let got = tries(&stage, &company, &["--permission-mode", "bypass"]).await;
    assert!(went_out(&got[0]) && went_out(&got[2]) && fetches_pages(&stage), "{got:#?}");
}

/// A rule that refuses a host holds too when the host stands in a script, and every other one is open.
#[tokio::test]
async fn a_rule_refuses_a_host_that_nobody_could_see() {
    let company = json!({});
    for (rule, is_shut) in
        [("Bash(network:fonts.test)", true), ("Bash(network:*.test)", true), ("Bash(network:test)", false)]
    {
        let stage = stage().await;
        set(&stage, &json!({"permissions": {"deny": [rule]}}));
        let got = tries(&stage, &company, &["--permission-mode", "bypass"]).await;
        assert_eq!(went_out(&got[0]), !is_shut, "{rule}: {got:#?}");
        assert_eq!(got[0].contains(REFUSED), is_shut, "{rule}: {got:#?}");
    }
}

/// A command with a host open keeps the socket of a program outside that the person opened.
#[tokio::test]
async fn a_host_takes_no_socket_away() {
    let stage = Stage::apart().await;
    // Short, because the name of a socket has room for 104 bytes.
    let folder = tempfile::tempdir_in(std::env::var("HOME").unwrap()).unwrap();
    let at = folder.path().join("s");
    let listener = std::os::unix::net::UnixListener::bind(&at).unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let _ = std::io::Write::write_all(&mut { stream }, b"hello from outside");
        }
    });
    let place = at.display().to_string();
    let ask = format!(
        "import socket\ns = socket.socket(socket.AF_UNIX)\ns.connect('{place}')\nprint(s.recv(99))\n"
    );
    stage.write("ask.py", &ask);
    set(&stage, &json!({"sandbox": {"network": {"allowedDomains": ["fonts.test"], "unixSockets": [place]}}}));
    stage.model.push(Reply::tool_calls(&[("c1", "Bash", json!({"command": "python3 ask.py"}))]));
    stage.model.push(Reply::text("Done."));
    let ended = stage.run(&["-p", "go", "--trust"]).await;
    assert_eq!(ended.stdout, "Done.\n", "{}", ended.stderr);
    let got = results(&stage);
    assert!(got[0].contains("hello from outside"), "{got:#?}");
}
