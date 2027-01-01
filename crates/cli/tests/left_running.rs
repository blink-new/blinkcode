//! What a run without a person leaves running: the same as a shell would.

#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "a test may panic")]

mod support;

use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    path::Path,
    process::Command,
    time::Duration,
};

use blinkcode_testkit::{Key, Reply, look::is_idle};
use serde_json::{Value, json};
use support::{calls::*, person::*, *};

const JSON: &[&str] = &["-p", "go", "--permission-mode", "bypass", "--output-format", "json"];

fn outside(command: &str) -> (&'static str, Value) {
    ("Bash", json!({"command": command, "unconfined_reason": "others connect to it"}))
}

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

/// Waits inside a command until somebody answers.
fn until_up(port: u16) -> String {
    let ask = format!("import socket; socket.create_connection((\"127.0.0.1\", {port}))");
    format!("until python3 -c '{ask}' 2>/dev/null; do sleep 0.1; done")
}

/// Plays the calls, and gives the result line and what was said beside it. Waiting for a server fails here.
async fn play(stage: &Stage, calls: &[(&str, Value)]) -> (Value, String) {
    plan(stage, calls);
    let ended = tokio::time::timeout(Duration::from_secs(30), stage.run(JSON)).await;
    let ended = ended.expect("the run ends although something goes on");
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    (ended.result(), ended.stderr)
}

/// Does what the result says to end what is left, and nothing else.
fn end(left: &Value) {
    let command = left["end_with"].as_str().unwrap();
    assert!(Command::new("sh").args(["-c", command]).status().unwrap().success(), "{command}");
}

/// It says a word for each request. Python's own `http.server` asks for the name of the computer before it
/// listens, and on some Macs that answer takes half a minute.
const SERVER: &str = r#"
import socketserver, sys
class Answer(socketserver.StreamRequestHandler):
    def handle(self):
        print("asked for", self.rfile.readline().decode().strip(), flush=True)
        self.wfile.write(b"here")
socketserver.TCPServer(("127.0.0.1", int(sys.argv[1])), Answer).serve_forever()
"#;

fn ask(port: u16) -> Option<String> {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).ok()?;
    stream.write_all(b"GET /answer\n").ok()?;
    let mut answer = String::new();
    stream.read_to_string(&mut answer).ok()?;
    Some(answer)
}

async fn until(what: &str, is_so: impl Fn() -> bool) {
    let wait = async {
        while !is_so() {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    };
    tokio::time::timeout(HANGS, wait).await.unwrap_or_else(|_| panic!("{what}"));
}

/// A server that the task asks for has to be there when the agent is done: whoever checks the work
/// connects to it then. Terminal-Bench has three such tasks, and programs that wait for the server or
/// end it solve none of them. Whether it prints into a file or to us makes no difference.
#[tokio::test]
async fn a_server_started_on_purpose_goes_on_when_the_run_is_over() {
    for (start, to_us) in [("nohup python3", false), ("python3", true)] {
        let stage = Stage::new([]).await;
        stage.write("server.py", SERVER);
        let port = free_port();
        let log = if to_us { "" } else { "> server.log 2>&1" };
        let serve = format!("{start} server.py {port} {log} &");
        // Without walls, as in a container that allows none. In the sandbox nobody outside could connect.
        let (result, said) = play(&stage, &[outside(&serve), outside(&until_up(port))]).await;
        let left = &result["left_running"][0];
        let answers = [ask(port), ask(port)];
        let file = left["output"].as_str().unwrap_or_default().to_owned();
        if to_us {
            // It says something for each request, and would end if nobody read that any more.
            let heard =
                || std::fs::read_to_string(&file).is_ok_and(|text| text.matches("/answer").count() == 2);
            until("its words to be in the file", heard).await;
        }
        end(left);
        assert!(
            answers.iter().all(|answer| answer.as_ref().is_some_and(|text| text == "here")),
            "{answers:?}"
        );
        assert_eq!((left["id"].as_str(), left["command"].as_str()), (Some("shell_1"), Some(&*serve)));
        let end_with = left["end_with"].as_str().unwrap();
        assert!(said.contains("shell_1 goes on after this run") && said.contains(end_with), "{said}");
        until("it to end", || TcpStream::connect(("127.0.0.1", port)).is_err()).await;
    }
}

/// A daemon leaves the process group of its command. It goes on as well, also when it prints to us.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_daemon_goes_on_too() {
    let stage = Stage::apart().await;
    let daemon = "setsid sh -c 'echo $$ > pid; while true; do echo beat; echo x >> beats; sleep 0.1; done' &";
    play(&stage, &[outside(daemon)]).await;
    let beats = || stage.read("beats").len();
    let before = beats();
    until("it to go on", || beats() > before + 6).await;
    assert!(Command::new("kill").arg(stage.read("pid").trim()).status().unwrap().success());
}

/// Nobody is there any more who could end them, and nobody let them go. They would use the processor for
/// good.
#[tokio::test]
async fn a_killed_run_takes_its_commands_along() {
    let stage = Stage::apart().await;
    let beat = |name: &str| format!("while true; do echo x >> {name}; sleep 0.05; done");
    let held = format!("({}) & echo started", beat("held"));
    plan(&stage, &[("Bash", json!({"command": held})), outside(&beat("plain"))]);
    let mut run = stage.command(JSON).spawn().unwrap();
    let count =
        || ["held", "plain"].map(|name| stage.project.path().join(name).metadata().map_or(0, |a| a.len()));
    until("both to run", || count().iter().all(|count| *count > 6)).await;
    run.kill().await.unwrap();
    tokio::time::sleep(Duration::from_secs(2)).await;
    let after = count();
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(count(), after);
}

/// In the sandbox it goes on behind the same walls, and nothing opens because we are gone.
#[tokio::test]
async fn what_goes_on_in_the_sandbox_stays_there() {
    let stage = Stage::apart().await;
    // Nobody can know from the line where it goes, so no place is named.
    let beat =
        "(while true; do echo beat; echo x >> beats; touch ~/$(echo out) 2>/dev/null; sleep 0.1; done) &";
    let (result, _) = play(&stage, &[("Bash", json!({"command": beat}))]).await;
    let told = &results(&stage)[0];
    assert!(told.contains("also when you are done"), "{told}");
    assert!(told.contains("nobody outside the sandbox"), "{told}");
    let beats = || stage.read("beats").len();
    let before = beats();
    until("it to go on", || beats() > before + 6).await;
    let left = &result["left_running"][0];
    let file = Path::new(left["output"].as_str().unwrap()).to_owned();
    let size = || file.metadata().unwrap().len();
    let printed = size();
    until("it to print into its file", || size() > printed).await;
    end(left);
    let last = beats();
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(beats() <= last + 2, "it has ended");
    assert!(!stage.home.path().join("out").exists(), "it is held as before");
}

/// The files of such a session go with it, so nothing points there, and what it leaves running can print on.
#[tokio::test]
async fn a_run_that_keeps_nothing_names_no_file() {
    let stage = Stage::apart().await;
    let beat = "(while true; do echo beat; echo beat >> beats; sleep 0.1; done) & echo started";
    plan(&stage, &[("Bash", json!({"command": beat}))]);
    let ended = stage.run(&[JSON, &["--no-session-persistence"]].concat()).await;
    let left = &ended.result()["left_running"][0];
    assert!(left["output"].is_null(), "{left}");
    assert!(ended.stderr.contains("Its output is lost from here on."), "{}", ended.stderr);
    let beats = || stage.read("beats").len();
    let before = beats();
    until("it to go on", || beats() > before + 20).await;
    end(left);
}

/// What isn't left running on purpose is gone when we are, and not only told to go: nobody would end it any more.
#[tokio::test]
async fn a_command_that_took_too_long_ends_with_the_run() {
    let stage = Stage::apart().await;
    let beat = "while true; do echo x >> beats; sleep 0.05; done";
    let (result, said) = play(&stage, &[("Bash", json!({"command": beat, "timeout": 1000}))]).await;
    let last = stage.read("beats");
    assert_eq!(result["left_running"], json!([]));
    assert!(said.contains("shell_1 still ran and ends with this run"), "{said}");
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(stage.read("beats"), last, "it goes on without us");
}

/// The same when a person leaves the screen.
#[tokio::test(flavor = "multi_thread")]
async fn a_command_in_the_background_ends_with_the_screen() {
    let stage = Stage::apart().await;
    let beat = "echo $$ > pid; while true; do echo x >> beats; sleep 0.05; done";
    let call = json!({"command": beat, "run_in_background": true});
    stage.model.push(Reply::tool_calls(&[("c1", "Bash", call)]));
    stage.model.push(Reply::text("It runs."));
    let terminal = open(&stage, &["--permission-mode", "bypass"], &[]);
    say(&terminal, "start it");
    terminal.wait_for("It runs.").unwrap();
    until("it to run", || stage.project.path().join("beats").exists()).await;
    assert_eq!(leave(terminal), 0);
    let last = stage.read("beats");
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(stage.read("beats"), last, "it goes on without us");
}

/// F-0202: words that were sent while a command runs don't have to wait for it. It goes on by itself, and
/// the words are in the next request.
#[tokio::test(flavor = "multi_thread")]
async fn a_message_gets_past_a_running_command() {
    let stage = Stage::apart().await;
    let wait = json!({"command": "touch runs; until [ -e go ]; do sleep 0.02; done; touch went_on"});
    stage.model.push(Reply::tool_calls(&[("b", "Bash", wait)]));
    stage.model.push(Reply::text("Green it is."));
    stage.model.push(Reply::text("And it is done."));
    let terminal = open(&stage, &["--permission-mode", "acceptEdits"], &[]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    say(&terminal, "Paint the shop");
    until("the command", || stage.project.path().join("runs").exists()).await;
    say(&terminal, "Make it green");
    terminal.press(Key::Ctrl('b')).unwrap();
    terminal.wait_for("Green it is.").unwrap();
    let asked = stage.asked()[1]["messages"].to_string();
    assert!(asked.contains("Make it green") && asked.contains("sent it to the background"), "{asked}");
    assert!(!stage.project.path().join("went_on").exists());
    stage.write("go", "");
    until("its end", || stage.project.path().join("went_on").exists()).await;
    terminal.wait_for("And it is done.").unwrap();
    assert_eq!(leave(terminal), 0);
}

/// The program is killed while a command runs in the background. The next one says so to the person, and to the
/// model, which else would wait for it. Whoever only looks and leaves uses nothing up.
#[tokio::test(flavor = "multi_thread")]
async fn after_a_kill_both_hear_what_is_gone() {
    let stage = Stage::new([]).await;
    let server = json!({"command": "touch up; exec sleep 600", "run_in_background": true});
    stage.model.push(Reply::tool_calls(&[("b", "Bash", server)]));
    stage.model.push(Reply::text("It is up."));
    let mode = ["--permission-mode", "acceptEdits"];
    let mut terminal = open(&stage, &mode, &[]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    say(&terminal, "Start it");
    terminal.wait_for("It is up.").unwrap();
    let process = terminal.process_id().unwrap().to_string();
    assert!(Command::new("kill").args(["-9", &process]).status().unwrap().success());
    terminal.wait_for_exit().unwrap();
    drop(terminal);

    let again = [&["--continue"], &mode[..]].concat();
    for _ in 0..2 {
        let terminal = open(&stage, &again, &[]);
        terminal.wait_for("These background commands ended with the program: shell_1").unwrap();
        assert_eq!(leave(terminal), 0);
    }
    stage.model.push(Reply::text("Then I start it again."));
    let ended = stage.run(&["-p", "Is it up?", "--continue"]).await;
    assert!(ended.stderr.contains("shell_1 (`touch up; exec sleep 600`)"), "{}", ended.stderr);
    let sent = stage.asked().last().unwrap()["messages"].to_string();
    assert!(sent.contains("they ended with it: shell_1") && sent.contains("Is it up?"), "{sent}");

    // It is said once.
    stage.model.push(Reply::text("Yes."));
    let ended = stage.run(&["-p", "And now?", "--continue"]).await;
    assert!(!ended.stderr.contains("shell_1"), "{}", ended.stderr);
    let sent = stage.asked().last().unwrap()["messages"].to_string();
    assert_eq!(sent.matches("they ended with it: shell_1").count(), 1, "{sent}");
}

/// It writes a file after the program is gone. The next session of that kind asks about it, and what the person
/// writes later is nobody's.
#[tokio::test(flavor = "multi_thread")]
async fn undo_asks_about_what_was_written_after_the_program() {
    let stage = Stage::new([]).await;
    let work = "(until [ -e go ]; do sleep 0.02; done; echo late > late.txt) & echo up";
    let (result, _) = play(&stage, &[("Bash", json!({"command": work}))]).await;
    let id = result["session_id"].as_str().unwrap();
    stage.write("go", "");
    let late = stage.project.path().join("late.txt");
    until("the command to write", || late.exists()).await;

    let terminal = open(&stage, &["--resume", id], &[]);
    terminal.wait_for("Ask a follow-up").unwrap();
    say(&terminal, "/undo");
    let screen = terminal.wait_for("Leave everything as it is").unwrap();
    let is_kept = |name: &str| screen.lines().any(|row| row.contains("Keep") && row.contains(name));
    assert!(is_kept("late.txt") && screen.contains("maybe by you"), "{screen}");
}

/// What a run left running on purpose isn't called gone. But nobody watches it any more.
#[tokio::test]
async fn what_was_left_running_is_not_called_gone() {
    let stage = Stage::new([]).await;
    // As a shell would leave it: the command is over, and what it started goes on.
    let (result, _) = play(&stage, &[("Bash", json!({"command": "sleep 600 & echo up"}))]).await;
    let id = result["session_id"].as_str().unwrap();
    stage.model.push(Reply::text("It may be."));
    let ended = stage.run(&["-p", "Does it run?", "--resume", id]).await;
    end(&result["left_running"][0]);
    assert!(!ended.stderr.contains("ended with the program"), "{}", ended.stderr);
    let sent = stage.asked().last().unwrap()["messages"].to_string();
    assert!(sent.contains("may still run, but nobody watches them any more: shell_1"), "{sent}");
}
