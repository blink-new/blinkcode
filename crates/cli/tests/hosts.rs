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
