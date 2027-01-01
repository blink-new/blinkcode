//! Commands on Windows. Nothing confines them there, and the runner says so.

#![cfg(windows)]
#![allow(clippy::unwrap_used, reason = "a test may panic")]

use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use blinkcode_api::{CommandError, CommandRequest, CommandRunner, Confinement, RunningCommand, Stream};
use blinkcode_sandbox::SandboxRunner;

const LONG: Duration = Duration::from_secs(30);
const SHORT: Duration = Duration::from_secs(3);

fn request(folder: &Path, command: &str) -> CommandRequest {
    let (command, cwd) = (command.into(), folder.to_owned());
    CommandRequest { command, cwd, env: vec![], confinement: Confinement::None, terminal: None }
}

async fn start(folder: &Path, command: &str) -> Box<dyn RunningCommand> {
    SandboxRunner::new().start(request(folder, command)).await.unwrap()
}

async fn run(folder: &Path, command: &str) -> (i32, String, String) {
    let mut running = start(folder, command).await;
    let (mut out, mut err) = (String::new(), String::new());
    let read = async {
        while let Some(chunk) = running.output().recv().await {
            let to = if chunk.stream == Stream::Out { &mut out } else { &mut err };
            to.push_str(&String::from_utf8_lossy(&chunk.bytes));
        }
        running.wait().await.unwrap()
    };
    let code = tokio::time::timeout(LONG, read).await.expect("it takes too long");
    (code, out, err)
}

async fn until(running: &mut Box<dyn RunningCommand>, text: &str) {
    let mut said = String::new();
    let read = async {
        while !said.contains(text) {
            let chunk = running.output().recv().await.expect("it ended too early");
            said.push_str(&String::from_utf8_lossy(&chunk.bytes));
        }
    };
    tokio::time::timeout(LONG, read).await.unwrap_or_else(|_| panic!("no {text:?}"));
}

/// Whether a file is written again after it was removed. `true` can take long on a busy computer.
fn beats(file: &PathBuf, longest: Duration) -> bool {
    let _ = std::fs::remove_file(file);
    let end = Instant::now() + longest;
    while Instant::now() < end {
        if file.exists() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    false
}

/// SAFE-013: the Bash of Git, not that of another system, and the text arrives as it was written.
#[tokio::test]
async fn a_command_runs_in_bash_as_it_was_written() {
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("a b.txt"), "text").unwrap();
    let text = "echo out; echo err >&2; exit 3";
    assert_eq!(run(folder.path(), text).await, (3, "out\n".into(), "err\n".into()));
    let odd = r#"echo "a  \"b\"" '*' 'c\d\' "$((1+1))" && cat a*.txt && uname -s"#;
    let (code, out, err) = run(folder.path(), odd).await;
    assert!(code == 0 && out.starts_with("a  \"b\" * c\\d\\ 2\ntext"), "{out}{err}");
    assert!(out.contains("MINGW") || out.contains("MSYS"), "{out}");
    assert_eq!(run(folder.path(), "echo|wc").await.0, 0);
    assert_eq!(run(folder.path(), "echo first\necho second").await.1, "first\nsecond\n");
}

#[tokio::test]
async fn output_arrives_as_it_is_printed_and_input_goes_in() {
    let folder = tempfile::tempdir().unwrap();
    let mut running = start(folder.path(), "echo first; read line; echo second $line").await;
    until(&mut running, "first").await;
    assert!(running.is_alive());
    running.write(b"typed\n").await.unwrap();
    until(&mut running, "second typed").await;
    assert_eq!(running.wait().await, Ok(0));
}

/// SAFE-006, SAFE-163, AGENT-083, AGENT-221: everything a command started is in its job.
#[tokio::test]
async fn stopping_ends_all_of_it() {
    let folder = tempfile::tempdir().unwrap();
    let beat = folder.path().join("beat");
    let server = "(while true; do echo beat; date > beat; sleep 0.05; done) & echo started";
    let mut running = start(folder.path(), server).await;
    assert_eq!(tokio::time::timeout(LONG, running.wait()).await.unwrap(), Ok(0));
    assert!(beats(&beat, LONG) && running.is_alive(), "it outlives the shell");
    running.stop(Duration::from_millis(10)).await.unwrap();
    assert!(!running.is_alive() && !beats(&beat, SHORT));

    let running = start(folder.path(), server).await;
    assert!(beats(&beat, LONG));
    drop(running);
    assert!(!beats(&beat, SHORT), "dropping ends it too");
}

#[tokio::test]
async fn detached_means_it_goes_on() {
    let folder = tempfile::tempdir().unwrap();
    let beat = folder.path().join("beat");
    let server = "while [ ! -e stop ]; do echo beat; date > beat; sleep 0.05; done; touch stopped";
    let running = start(folder.path(), server).await;
    assert!(beats(&beat, LONG));
    running.detach();
    for _ in 0..5 {
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(beats(&beat, LONG), "also when it prints");
    }
    std::fs::write(folder.path().join("stop"), "").unwrap();
    assert!(beats(&folder.path().join("stopped"), LONG));
}

/// SAFE-080, MODEL-301
#[tokio::test]
async fn keys_are_not_in_the_environment() {
    // SAFETY: nothing else runs in this process yet.
    unsafe {
        std::env::set_var("SERVICE_API_KEY", "SECRET");
        std::env::set_var("HARMLESS", "kept");
    }
    let folder = tempfile::tempdir().unwrap();
    let (_, out, _) = run(folder.path(), "env; command -v git").await;
    assert!(!out.contains("SECRET") && out.contains("HARMLESS=kept") && out.contains("git"), "{out}");
}

/// What Windows can't do is said, and nothing runs instead.
#[tokio::test]
async fn nothing_claims_to_be_confined() {
    let runner = SandboxRunner::new();
    assert!(!runner.can_confine() && runner.why_unconfined().unwrap().contains("on Windows"));
    let folder = tempfile::tempdir().unwrap();
    let mut asked = request(folder.path(), "echo x > ran");
    asked.confinement = Confinement::Sandbox {
        writable: vec![],
        read_only: vec![],
        unreadable: vec![],
        readable: vec![],
        without_variables: Vec::new(),
        unix_sockets: vec![],
        network: false,
        only_hosts: None,
        alone: false,
        local_ports: vec![],
    };
    assert!(matches!(runner.start(asked).await, Err(CommandError::Sandbox(_))));
    let mut asked = request(folder.path(), "echo x > ran");
    asked.terminal = Some((24, 80));
    assert!(runner.start(asked).await.is_err());
    assert!(!folder.path().join("ran").exists());
}
