//! `Bash`, `BashOutput` and `KillShell` with a real shell.

#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "a test may panic")]

mod support;

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use blinkcode_api::{CommandError, CommandOutput, CommandRequest, CommandRunner, RunningCommand, Unreached};
use blinkcode_protocol::{Access, Secret};
use blinkcode_tools::Background;
use serde_json::json;
use support::{Bench, text};
use tokio::sync::mpsc;

/// CC-250, CC-254
#[tokio::test]
async fn output_and_exit_codes_reach_the_model() {
    let bench = Bench::new();
    assert_eq!(bench.ok("Bash", json!({"cmd": "echo out; echo err >&2"})).await.lines().count(), 2);
    assert_eq!(bench.ok("Bash", json!({"command": "true"})).await, "(no output)");
    let error = bench.err("Bash", json!({"command": "echo no; exit 3"})).await;
    assert_eq!(error, "no\n[exit code 3]");
    assert!(
        bench
            .err("Bash", json!({"command": "nosuchprogram"}))
            .await
            .contains("[exit code 127: a program was not found]")
    );
    assert_eq!(bench.ok("Bash", json!({"command": "echo a | grep b"})).await, "[exit code 1]");
    let quoted = json!({"command": "echo a | grep -E 'b|c;d'"});
    assert_eq!(bench.ok("Bash", quoted).await, "[exit code 1]");
    assert!(bench.err("Bash", json!({"command": "grep x f; false"})).await.contains("[exit code 1]"));
    assert!(bench.err("Bash", json!({"command": "kill -SEGV $$"})).await.contains("139: it crashed"));
}

/// The receipt of a turn is made from the exit code: there when a command has ended by itself,
/// and only then.
#[tokio::test]
async fn an_exit_code_says_how_a_command_really_ended() {
    let bench = Bench::new();
    let code = |name: &'static str, input: serde_json::Value| {
        let bench = &bench;
        async move {
            let output = bench.call(name, input).await.unwrap();
            (output.exit_code, output.is_error)
        }
    };
    assert_eq!(code("Bash", json!({"command": "true"})).await, (Some(0), false));
    assert_eq!(code("Bash", json!({"command": "exit 3"})).await, (Some(3), true));
    assert_eq!(code("Bash", json!({"command": "echo a | grep b"})).await, (Some(1), false));
    let background = json!({"command": "sleep 1.3; exit 4", "run_in_background": true});
    assert_eq!(code("Bash", background).await, (None, false));
    assert_eq!(code("BashOutput", json!({"shell_id": "shell_4", "timeout": 10_000})).await, (Some(4), false));
    assert_eq!(code("Bash", json!({"command": "sleep 30", "timeout": 1000})).await, (None, false));
    assert_eq!(code("KillShell", json!({"shell_id": "shell_5"})).await, (None, false));
    assert_eq!(code("BashOutput", json!({"shell_id": "shell_5"})).await, (None, false));
}

/// How each step of a line ended is noted when somebody asks for it, and the command can't notice: it prints the same
/// and ends the same, also when it looks at `$?`, `PIPESTATUS` or `$_`.
#[tokio::test]
async fn the_steps_of_a_line_are_noted_without_changing_it() {
    let (plain, mut noting) = (Bench::new(), Bench::new());
    noting.notes_steps = true;
    for (line, steps) in [
        ("sh -c 'echo a; exit 3' 2>&1 | tail -20", vec!["0", "0", "0 3 0", "0 3 0"]),
        (
            "sh -c 'exit 3' > f 2>&1; code=$?; tail -5 f; echo \"exit $code\"",
            vec!["0", "3 3", "0 0", "0 0", "0 0", "0 0"],
        ),
        ("sh -c 'exit 3' | cat; echo \"${PIPESTATUS[0]}\"", vec!["0", "0", "0 3 0", "0 0", "0 0"]),
        ("(cd / && sh -c 'exit 3') | cat; exit ${PIPESTATUS[0]}", vec!["0", "0 3 0", "3 3 0", "3 3 0"]),
        ("mkdir -p a/b && cd $_ && basename $PWD", vec!["0", "0 0", "0 0", "0 0", "0 0"]),
        (
            "set -eu; false | true; echo $?; false; echo never",
            vec!["0", "0 0", "0 0", "0 1 0", "0 0", "1 1", "1 1"],
        ),
        ("{ echo a; false; } > g; cat g", vec!["0", "0 0", "1 1", "0 0", "0 0"]),
        ("exec sh -c 'exit 5'", vec![]),
    ] {
        let input = || json!({"command": line});
        let (one, two) =
            (plain.call("Bash", input()).await.unwrap(), noting.call("Bash", input()).await.unwrap());
        let text = |bench: &Bench, output: &blinkcode_api::ToolOutput| {
            format!("{:?}", output.content).replace(&bench.root().display().to_string(), "")
        };
        assert_eq!((one.exit_code, text(&plain, &one)), (two.exit_code, text(&noting, &two)), "{line}");
        assert!(one.steps.is_empty(), "{line}");
        // Before the first command there was only our own.
        let noted = two.steps.iter().enumerate().map(|(at, step)| {
            let codes = if at == 0 { &step[..1] } else { &step[..] };
            codes.iter().map(ToString::to_string).collect::<Vec<_>>().join(" ")
        });
        let mut noted: Vec<_> = noted.collect();
        // In the middle of a pipe nobody asks what came before it.
        noted
            .iter_mut()
            .zip(&steps)
            .filter(|(_, wanted)| **wanted == "0")
            .for_each(|(step, _)| "0".clone_into(step));
        assert_eq!(noted, steps, "{line}");
        for bench in [&plain, &noting] {
            bench.ok("Bash", json!({"command": format!("cd {}", bench.root().display())})).await;
        }
    }
}

/// CC-251, SAFE-037
#[tokio::test]
async fn the_folder_is_kept_and_variables_are_not() {
    let bench = Bench::new();
    bench.write("sub/a.txt", "here\n");
    let sub = bench.root().join("sub");
    let moved = bench.ok("Bash", json!({"command": "cd sub && export A=1"})).await;
    assert_eq!(moved, format!("[you are now in {}]\n", sub.display()));
    assert_eq!(
        bench.ok("Bash", json!({"command": "pwd; echo \"[$A]\""})).await,
        format!("{}\n[]\n", sub.display())
    );
    // Every tool starts from there, and says so when something is not found.
    assert_eq!(bench.ok("Read", json!({"file_path": "a.txt"})).await, "1\there\n");
    let error = bench.err("Read", json!({"file_path": "b.md"})).await;
    assert!(error.contains(&format!("Relative paths start at {}", sub.display())), "{error}");
    assert!(
        matches!(bench.access("Bash", json!({"command": "ls"})).unwrap(), Access::Execute { cwd, .. } if cwd == sub)
    );

    std::fs::remove_dir_all(&sub).unwrap();
    let error = bench.err("Bash", json!({"command": "touch made"})).await;
    assert!(error.contains("is gone. You are back in") && !bench.root().join("made").exists(), "{error}");
    assert_eq!(bench.ok("Bash", json!({"command": "pwd"})).await, format!("{}\n", bench.root().display()));
    // A failed command moves the shell as well, like any shell.
    std::fs::create_dir(bench.root().join("x")).unwrap();
    assert!(bench.err("Bash", json!({"command": "cd x; false"})).await.contains("you are now in"));
}

/// Two agents have two shells.
#[tokio::test]
async fn an_agent_moves_only_itself() {
    let mut bench = Bench::new();
    bench.write("sub/a.txt", "");
    bench.agent = Some("one".into());
    bench.ok("Bash", json!({"command": "cd sub"})).await;
    bench.agent = None;
    assert_eq!(bench.ok("Bash", json!({"command": "pwd"})).await, format!("{}\n", bench.root().display()));
}

/// CC-252, CX-126, OC-079
#[tokio::test]
async fn a_flood_keeps_its_start_and_its_end() {
    let bench = Bench::new();
    let text = bench.ok("Bash", json!({"command": "seq -f %.0f 1 2000000"})).await;
    assert!(text.len() < 31_000, "{}", text.len());
    assert!(text.starts_with("1\n2\n") && text.ends_with("1999999\n2000000\n"), "{text}");
    let file = std::fs::read_dir(bench.outputs()).unwrap().next().unwrap().unwrap().path();
    assert!(text.contains(file.to_str().unwrap()));
    assert_eq!(std::fs::read_to_string(file).unwrap().lines().count(), 2_000_000);
}

#[tokio::test]
async fn progress_is_folded() {
    let bench = Bench::new();
    let bar = "for i in $(seq 0 100); do printf '\\rLoading %d%%' $i; done; echo; \
               for i in $(seq 0 100); do echo \"Step $i%\"; done; for i in 1 2 3 4; do echo same; done";
    let text = bench.ok("Bash", json!({"command": bar})).await;
    assert!(
        text.starts_with("Loading 100%\nStep 100%\nsame\n[the line above 3 more times]\n[100 progress lines"),
        "{text}"
    );
}

/// SAFE-066, SAFE-067, and an output that pretends to be the shell.
#[tokio::test]
async fn control_codes_do_nothing() {
    let bench = Bench::new();
    let command = r"printf '\033[31mred\033[0m\033]52;c;U2VjcmV0\007\033]7773;0;/\007\033[2J\n'";
    assert_eq!(bench.ok("Bash", json!({"command": command})).await, "red\n");
}

/// SAFE-015, SAFE-016, SAFE-017, SAFE-018, SAFE-062, SAFE-064
#[tokio::test]
async fn odd_commands_are_refused_or_run_as_shown() {
    let bench = Bench::new();
    assert!(bench.err("Bash", json!({"command": " \n"})).await.contains("`command` is empty"));
    assert!(bench.err("Bash", json!({"command": "a\0b"})).await.contains("NUL"));
    assert!(bench.err("Bash", json!({"command": "x".repeat(1_000_000)})).await.contains("too long"));
    let lines = json!({"command": "printf a\r\nprintf b\r\n"});
    assert!(
        matches!(bench.access("Bash", lines.clone()).unwrap(), Access::Execute { command, .. } if command == "printf a\nprintf b\n")
    );
    assert_eq!(bench.ok("Bash", lines).await, "ab\n");
    assert!(bench.err("Bash", json!({"command": "echo \"open"})).await.contains("exit code 2"));
    // SAFE-018
    let title = bench.tool("Bash").title(&json!({"command": "echo safe \u{202e}; rm -rf x\nls"}));
    assert_eq!(title, "echo safe \\u{202e}; rm -rf x ls");
    let reason = json!({"command": "ls", "unconfined_reason": ""});
    assert!(matches!(bench.access("Bash", reason).unwrap(), Access::Execute { unconfined_reason: None, .. }));
}

/// SAFE-009: a program that wants input gets an end at once instead of a wait.
#[tokio::test]
async fn nothing_waits_for_input_that_never_comes() {
    let bench = Bench::new();
    let started = Instant::now();
    assert_eq!(bench.ok("Bash", json!({"command": "cat; read x; echo done"})).await, "done\n");
    assert_eq!(bench.ok("Bash", json!({"command": "cat <<'END'\nsome 'text'\nEND"})).await, "some 'text'\n");
    assert!(started.elapsed() < Duration::from_secs(3));
}

#[tokio::test]
async fn a_question_nobody_can_answer_is_reported() {
    let bench = Bench::new();
    let text = bench.ok("Bash", json!({"command": "printf 'Overwrite? [y/N] '; sleep 60"})).await;
    assert!(text.contains("wait for an answer to `Overwrite? [y/N]`") && text.contains("shell_1"), "{text}");
    assert!(bench.ok("KillShell", json!({"shell_id": "shell_1"})).await.starts_with("Stopped shell_1"));
}

/// CX-124, CX-125: a program in a terminal can be answered.
#[tokio::test]
async fn a_program_in_a_terminal_is_answered() {
    let bench = Bench::new();
    let ask = "test -t 0 && read -p 'Name? ' name && echo \"Hello $name\"";
    let text = bench.ok("Bash", json!({"command": ask, "tty": true})).await;
    assert!(text.starts_with("Name?") && text.contains("BashOutput `input`"), "{text}");
    let typed = json!({"shell_id": "1", "input": "Ada\n"});
    assert!(
        matches!(bench.access("BashOutput", typed.clone()).unwrap(), Access::Execute { command, .. } if command == "Ada\n")
    );
    let text = bench.ok("BashOutput", typed).await;
    assert!(text.contains("Hello Ada\n") && text.ends_with("[ended with exit code 0]"), "{text}");
    bench.ok("Bash", json!({"command": "sleep 30", "run_in_background": true})).await;
    assert!(
        bench
            .err("BashOutput", json!({"shell_id": "shell_2", "input": "x"}))
            .await
            .contains("start it with tty")
    );
}

/// CC-253, OC-067: nothing is lost when the time is up.
#[tokio::test]
async fn a_long_command_goes_on_in_the_background() {
    let bench = Bench::new();
    let text = bench.ok("Bash", json!({"command": "echo one; sleep 2; echo two", "timeout": 1000})).await;
    assert!(
        text.starts_with("one\n[It still runs after 1 s, so it goes on in the background as shell_1."),
        "{text}"
    );
    let note = bench.host.event(|_, ended| ended).await;
    assert!(note.contains("shell_1 (echo one; sleep 2; echo two) ended with exit code 0"), "{note}");
    assert!(note.ends_with("Its last lines:\ntwo"), "{note}");
}

/// CC-253, CC-279: woken at the end, at a line, and after a time.
#[tokio::test]
async fn the_model_is_woken_and_need_not_ask() {
    let bench = Bench::new();
    let build = "sleep 1.5; echo 'error: bad'; sleep 1; echo fine; exit 4";
    let start = json!({"command": build, "run_in_background": "true", "wake_after": 1200});
    let text = bench.ok("Bash", start).await;
    assert!(text.contains("shell_1 runs in the background. You are told when it ends"), "{text}");
    assert_eq!(bench.host.started.lock().unwrap()[0].0, "shell_1");
    bench.host.event(|note, ended| !ended && note.contains("still runs after 1 s")).await;
    let end = bench.host.event(|_, ended| ended).await;
    assert!(end.contains("exit code 4") && end.contains("error: bad\nfine"), "{end}");
    let left = bench.ok("BashOutput", json!({"shell_id": "shell_1"})).await;
    assert_eq!(left, "error: bad\nfine\n[ended with exit code 4]");
    let again = bench.ok("BashOutput", json!({"shell_id": "shell_1"})).await;
    assert_eq!(again, "[ended with exit code 4]");
}

#[tokio::test]
async fn a_server_is_ready_when_its_line_comes() {
    let bench = Bench::new();
    let server = "sleep 0.5; echo listening on 8080; while true; do sleep 0.5; echo tick; done";
    let started = Instant::now();
    let start = json!({"command": server, "run_in_background": true, "wake_on": "listening|panic"});
    let text = bench.ok("Bash", start).await;
    assert!(text.starts_with("listening on 8080\n[shell_1 runs"), "{text}");
    assert!(started.elapsed() < Duration::from_secs(5));
    let ticks =
        bench.ok("BashOutput", json!({"shell_id": "shell_1", "filter": "tick", "timeout": 5000})).await;
    assert!(ticks.starts_with("tick\n"), "{ticks}");
    assert!(bench.ok("KillShell", json!({"shell_id": "shell_1"})).await.contains("Stopped"));
    // It was the model itself that ended it: gone from the list, and no reason to wake it.
    assert_eq!(bench.host.event(|_, ended| ended).await, "");
    assert!(bench.ok("KillShell", json!({"shell_id": "shell_1"})).await.contains("had already ended"));
    let error = bench.err("BashOutput", json!({"shell_id": "9"})).await;
    assert_eq!(error, "There is no command `9`. None is running.");
}

#[tokio::test]
async fn a_background_command_that_fails_at_once_says_so() {
    let bench = Bench::new();
    let error = bench.err("Bash", json!({"command": "nosuchserver", "run_in_background": true})).await;
    assert!(error.contains("exit code 127"), "{error}");
    assert!(bench.host.started.lock().unwrap().is_empty());
}

/// SAFE-006: what a command leaves behind is named, watched and ended with the session.
#[tokio::test]
async fn a_server_started_with_an_ampersand_survives_the_call() {
    let bench = Bench::new();
    let text =
        bench.ok("Bash", json!({"command": "(while true; do date > beat; sleep 0.1; done) & echo $!"})).await;
    assert!(text.contains("[something it started goes on as shell_1; KillShell stops it]"), "{text}");
    let beats = || {
        std::fs::metadata(bench.root().join("beat"))
            .is_ok_and(|about| about.modified().unwrap().elapsed().unwrap() < Duration::from_millis(900))
    };
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(beats(), "it was stopped with the call");
    bench.ok("KillShell", json!({"shell_id": "shell_1"})).await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(!beats(), "it outlived KillShell");
}

/// One that never stops talking doesn't hold up the result either.
#[tokio::test]
async fn a_talkative_leftover_does_not_hold_the_call() {
    let bench = Bench::new();
    let started = Instant::now();
    let text = bench
        .ok("Bash", json!({"command": "(while true; do echo talk; sleep 0.01; done) & echo done"}))
        .await;
    assert!(text.contains("done") && text.contains("goes on as shell_1"), "{text}");
    assert!(started.elapsed() < Duration::from_secs(3), "{:?}", started.elapsed());
    bench.ok("KillShell", json!({"shell_id": "shell_1"})).await;
}

/// What the sandbox stops looks like any failure, so the result says how to go on. This also
/// shows that the tests with `BLINKCODE_TEST_CONFINED` are held by something.
#[tokio::test]
async fn a_command_the_sandbox_stops_gets_a_way_on() {
    let mut bench = Bench::new();
    let outside = tempfile::tempdir().unwrap();
    let touch = json!({"command": format!("touch {}/made", outside.path().display())});
    bench.confinement = bench.confined();
    let error = bench.err("Bash", touch.clone()).await;
    assert!(error.contains("[exit code 1]") && error.contains("unconfined_reason"), "{error}");
    assert!(!outside.path().join("made").exists());
    assert_eq!(bench.ok("Bash", json!({"command": "touch inside"})).await, "(no output)");
    bench.confinement = blinkcode_api::Confinement::None;
    bench.ok("Bash", touch).await;
    assert!(outside.path().join("made").exists());
}

/// On Linux a command sees folders that the project doesn't have. An agent doesn't read what another one was told.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn each_agent_hears_once_which_folders_are_only_of_the_sandbox() {
    let mut bench = Bench::new();
    bench.write(".claude/settings.json", "{}");
    let told = async |bench: &Bench, command: &str| {
        let output = bench.call("Bash", json!({"command": command})).await.unwrap();
        assert!(
            !support::text(&output).contains("because of the sandbox"),
            "the person reads this: {output:?}"
        );
        output.told
    };
    bench.confinement = blinkcode_api::Confinement::None;
    assert_eq!(told(&bench, "ls -A; echo .vscode").await, None, "nothing stands there");
    bench.confinement = bench.confined();
    assert_eq!(told(&bench, "echo .gitignore .claude").await, None, "the project has that one");
    let names = "`.blinkcode`, `.agents`, `.vscode`, `.mcp.json`, `.git`";
    let words = Some(format!("[Only there, and empty, because of the sandbox: {names}]"));
    assert_eq!(told(&bench, "ls -A").await, words);
    assert_eq!(told(&bench, "ls -A").await, None);

    // It prints nothing, and the command names one.
    bench.agent = Some("one".into());
    assert_eq!(told(&bench, "ls .vscode").await, words);
    assert_eq!(told(&bench, "ls -A .agents").await, None);
    // Named for another reason it may be said too.
    bench.agent = Some("two".into());
    for expected in [words, None] {
        assert_eq!(told(&bench, "echo 'docs: how .agents is read'").await, expected);
    }
}

/// SAFE-001, SAFE-002, SAFE-003
#[tokio::test]
async fn an_interrupt_ends_everything_and_keeps_the_output() {
    let bench = Bench::new();
    let cancel = bench.cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(700)).await;
        cancel.cancel();
    });
    let error = bench.err("Bash", json!({"command": "echo started; sleep 61 & sleep 62 | cat"})).await;
    assert!(error.starts_with("interrupted: stopped after") && error.contains("started\n"), "{error}");
    let left = std::process::Command::new("pgrep").args(["-f", "sleep 6[12]"]).output().unwrap();
    assert!(left.stdout.is_empty(), "{left:?}");
}

/// Nothing is left behind when the session ends, unless that was asked for.
#[tokio::test]
async fn the_end_of_the_session_ends_its_commands_unless_told_otherwise() {
    for keep in [false, true] {
        let bench = Bench::with(|options| options.keep_running = keep);
        let beat = bench.root().join("beat");
        let server = "echo up; while true; do echo beat; date > beat; sleep 0.1; done";
        let text = bench.ok("Bash", json!({"command": server, "run_in_background": true})).await;
        assert!(text.starts_with("up\nbeat\n"), "{text}");
        let runs = || {
            beat.metadata()
                .is_ok_and(|about| about.modified().unwrap().elapsed().unwrap() < Duration::from_millis(900))
        };
        assert!(runs());
        let bench = support::without_tools(bench);
        tokio::time::sleep(Duration::from_millis(1500)).await;
        assert_eq!(runs(), keep);
        let _ = std::process::Command::new("pkill").args(["-f", "date > beat"]).status();
        drop(bench);
    }
}

/// Whether something writes a good deal more into it. Only a file that stays as it is takes the whole time.
async fn grows(file: &std::path::Path) -> bool {
    let size = || file.metadata().map_or(0, |about| about.len());
    let enough = size() + 40;
    for _ in 0..200 {
        if size() > enough {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    false
}

/// The end of a run lets go of what a command left behind. What the model sent to the background goes on only when
/// that is wanted, and a command in a terminal never does, because its terminal goes.
#[tokio::test]
async fn the_end_of_a_run_lets_go_of_what_stays() {
    for wanted in [true, false] {
        let background = Background::default();
        let bench = Bench::with(|options| options.background = background.clone());
        let beat = |name: &str| format!("while true; do echo {name}; echo x >> {name}; sleep 0.1; done");
        let sent =
            |name: &str, tty: bool| json!({"command": beat(name), "run_in_background": true, "tty": tty});
        bench.ok("Bash", json!({"command": format!("({}) & echo up", beat("left"))})).await;
        bench.ok("Bash", sent("sent", false)).await;
        bench.ok("Bash", sent("terminal", true)).await;
        let left = background.leave(wanted, false).await;
        let names: Vec<&str> = left.iter().map(|left| left.id.as_str()).collect();
        assert_eq!(names, if wanted { vec!["shell_1", "shell_2"] } else { vec!["shell_1"] });
        let bench = support::without_tools(bench);
        let size = |name: &str| bench.root().join(name).metadata().map_or(0, |about| about.len());
        let ended: &[&str] = if wanted { &["terminal"] } else { &["sent", "terminal"] };
        for name in ["left", "sent"].iter().filter(|name| !ended.contains(name)) {
            assert!(grows(&bench.root().join(name)).await, "{name} goes on");
        }
        // By now the others had time to end, and here they would have had time to go on.
        let before: Vec<u64> = ended.iter().map(|name| size(name)).collect();
        assert!(grows(&bench.root().join("left")).await);
        let after: Vec<u64> = ended.iter().map(|name| size(name)).collect();
        for left in &left {
            let group = format!("-{}", left.group.unwrap());
            std::process::Command::new("kill").args(["--", &group]).status().unwrap();
        }
        assert_eq!(after, before, "{ended:?} ended");
    }
}

/// Commands may write to the folder of the outputs. A link in the place of a file there must not make us write
/// somewhere they may not, when we hand on what one of them still prints.
#[tokio::test]
async fn a_link_leads_nothing_out_when_the_run_ends() {
    let background = Background::default();
    let mut bench = Bench::with(|options| options.background = background.clone());
    bench.confinement = bench.confined();
    let private = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let target = private.path().join("profile");
    std::fs::write(&target, "mine\n").unwrap();
    let file = bench.outputs().join("shell_1.txt");
    let beat = "(while true; do echo beat; sleep 0.1; done) & echo up";
    bench.ok("Bash", json!({"command": beat})).await;
    let swap = format!("mv {0} {0}.old && ln -s {1} {0}; echo x >> {0}", file.display(), target.display());
    bench.call("Bash", json!({"command": swap})).await.ok();
    assert!(file.symlink_metadata().unwrap().is_symlink(), "a command can put it there");
    let left = background.leave(false, false).await;
    let old = bench.outputs().join("shell_1.txt.old");
    let goes_on = grows(&old).await;
    let group = format!("-{}", left[0].group.unwrap());
    std::process::Command::new("kill").args(["--", &group]).status().unwrap();
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "mine\n");
    assert!(goes_on, "it goes on into the file that was ours");
}

/// In the sandbox such a command writes to `/tmp`, which it may, into a file that is ours.
#[tokio::test]
async fn a_confined_command_that_stays_has_its_own_log() {
    use std::os::unix::fs::PermissionsExt;
    let mut bench = Bench::with(|options| options.keep_running = true);
    bench.confinement = bench.confined();
    let start =
        json!({"command": "echo up; echo oops >&2; sleep 60", "run_in_background": true, "wake_on": "oops"});
    let text = bench.ok("Bash", start).await;
    assert!(text.starts_with("up\noops\n[shell_1 runs"), "{text}");
    let log = bench.outputs().join("shell_1.log");
    assert_eq!(std::fs::read_to_string(&log).unwrap(), "up\noops\n");
    assert_eq!(log.metadata().unwrap().permissions().mode() & 0o777, 0o600);
    bench.ok("KillShell", json!({"shell_id": "shell_1"})).await;
}

#[tokio::test]
async fn errors_stay_between_the_lines_they_belong_to() {
    let bench = Bench::new();
    let command = "for i in 1 2 3 4 5 6 7 8 9; do echo $i; echo error $i >&2; done";
    let right: String = (1..=9).map(|i| format!("{i}\nerror {i}\n")).collect();
    for _ in 0..20 {
        assert_eq!(bench.ok("Bash", json!({"command": command})).await, right);
    }
}

/// The screen says how many lines it doesn't show, so it is told how many are missing.
#[tokio::test]
async fn a_long_output_tells_how_much_was_printed() {
    let bench = Bench::new();
    let output = bench.call("Bash", json!({"command": "seq 1 20000; exit 3"})).await.unwrap();
    let (display, text) = (output.display.clone().unwrap(), support::text(&output));
    let (missing, after) =
        (display["left_out"]["lines"].as_u64().unwrap(), display["left_out"]["after"].as_u64().unwrap());
    let numbers = text.lines().filter(|line| line.parse::<u32>().is_ok()).count() as u64;
    assert_eq!(numbers + missing, 20_000);
    let end: Vec<&str> = text.trim_end().lines().rev().take(after as usize).collect();
    assert_eq!(end[..2], ["[exit code 3]", "20000"]);
    assert!(end.iter().skip(1).all(|line| line.parse::<u32>().is_ok()), "{:?}", end.last());
    assert!(display["file"].as_str().is_some_and(|file| text.contains(file)), "{display}");
    let short = bench.call("Bash", json!({"command": "echo a"})).await.unwrap();
    assert_eq!(short.display.unwrap().get("left_out"), None);
}

/// Our data folder is hidden from commands. The outputs of this session are open to the next
/// command and to Read, and what lies beside them is not.
#[tokio::test]
async fn the_next_command_can_read_a_long_output() {
    let data = tempfile::tempdir().unwrap();
    std::fs::write(data.path().join("auth.json"), "SECRET").unwrap();
    let outputs = data.path().join("outputs/commands");
    let own = outputs.clone();
    let mut bench = Bench::with(|options| options.output_folder = own);
    bench.confinement = blinkcode_api::Confinement::Sandbox {
        writable: vec![bench.root(), outputs.clone()],
        unreadable: vec![data.path().to_owned()],
        read_only: vec![],
        readable: vec![],
        without_variables: Vec::new(),
        unix_sockets: vec![],
        network: false,
        only_hosts: None,
        alone: false,
        local_ports: vec![],
    };
    let text = bench.ok("Bash", json!({"command": "seq -f %.0f 1 20000"})).await;
    let file = text.split("The whole output is in ").nth(1).unwrap().split(" …]").next().unwrap();
    assert!(file.starts_with(outputs.to_str().unwrap()), "{file}");
    let run = |command: String| ("Bash", json!({"command": command}));
    let (bash, tail) = run(format!("tail -n 1 '{file}'; grep -c 1999 '{file}'"));
    assert_eq!(bench.ok(bash, tail).await, "20000\n12\n");
    let (bash, cat) = run(format!("cat '{}'/auth.json", data.path().display()));
    let refused = bench.err(bash, cat).await;
    assert!(refused.contains("[exit code") && !refused.contains("SECRET"), "{refused}");
    let (bash, swap) = run(format!("mv '{0}' /tmp/gone-$$ || rmdir '{0}'", outputs.display()));
    assert!(bench.err(bash, swap).await.contains("[exit code"), "the folder itself stays");
    assert!(bench.ok("Read", json!({"file_path": file, "offset": -1})).await.starts_with("20000\t20000\n"));
    let found = json!({"pattern": "^12345$", "path": outputs, "output_mode": "content"});
    assert!(bench.ok("Grep", found).await.ends_with("12345:12345"));
}

/// F-0467: a sandbox that can't be built ends the call. Nothing is tried without it.
#[tokio::test]
async fn a_sandbox_that_fails_is_never_left_out() {
    use blinkcode_api::{CommandError, CommandRequest, CommandRunner, Confinement, RunningCommand};
    #[derive(Default)]
    struct Fails(std::sync::Mutex<Vec<Confinement>>);
    #[async_trait::async_trait]
    impl CommandRunner for Fails {
        async fn start(&self, request: CommandRequest) -> Result<Box<dyn RunningCommand>, CommandError> {
            self.0.lock().unwrap().push(request.confinement);
            Err(CommandError::Sandbox("no user namespaces".into()))
        }
        fn can_confine(&self) -> bool {
            true
        }
    }
    let runner = std::sync::Arc::new(Fails::default());
    let mut bench = Bench::new();
    bench.commands = runner.clone();
    bench.confinement = bench.confined();
    for background in [false, true] {
        let run = json!({"command": "touch made", "run_in_background": background});
        assert!(bench.err("Bash", run).await.contains("the sandbox refused: no user namespaces"));
    }
    assert_eq!(*runner.0.lock().unwrap(), [bench.confined(), bench.confined()], "one try for each call");
    assert!(!bench.root().join("made").exists());
}

#[tokio::test]
async fn an_unwatched_command_has_a_limit() {
    let bench = Bench::with(|options| options.background_limit = Some(Duration::from_secs(2)));
    bench.ok("Bash", json!({"command": "sleep 60", "run_in_background": true})).await;
    let note = bench.host.event(|_, ended| ended).await;
    assert!(note.contains("was stopped: it reached the time limit"), "{note}");
}

/// The end of a command is told exactly once: by a result or by a note.
#[tokio::test]
async fn the_end_is_never_lost_between_looking_and_waking() {
    let bench = Bench::new();
    for n in 1..=12 {
        let start = json!({"command": format!("sleep 1.{n:02}; echo end"), "run_in_background": true});
        bench.ok("Bash", start).await;
    }
    for n in 1..=12 {
        let id = format!("shell_{n}");
        let said = bench.ok("BashOutput", json!({"shell_id": id, "timeout": 1})).await;
        let told = said.contains("[ended");
        let limit = Instant::now() + blinkcode_testkit::HANGS;
        let note = loop {
            let events = bench.host.events.lock().unwrap().clone();
            if let Some((_, note, _)) = events.into_iter().find(|(event, _, ended)| *event == id && *ended) {
                break note;
            }
            assert!(Instant::now() < limit, "{id}: no event");
            tokio::time::sleep(Duration::from_millis(20)).await;
        };
        assert!(told || !note.is_empty(), "{id} ended and nobody said so");
    }
}

/// Runs commands as they are, says that they were refused these hosts, and that this is their password.
struct Refusing(Arc<dyn CommandRunner>, Vec<String>, Vec<(String, Unreached)>);

const PASSWORD: &str = "way-out-4f1c9a7e22b05d";

struct RefusedOne(Box<dyn RunningCommand>, Vec<String>, Vec<(String, Unreached)>);

#[async_trait::async_trait]
impl CommandRunner for Refusing {
    async fn start(&self, request: CommandRequest) -> Result<Box<dyn RunningCommand>, CommandError> {
        Ok(Box::new(RefusedOne(self.0.start(request).await?, self.1.clone(), self.2.clone())))
    }
    fn can_confine(&self) -> bool {
        self.0.can_confine()
    }
}

#[async_trait::async_trait]
impl RunningCommand for RefusedOne {
    fn output(&mut self) -> &mut mpsc::Receiver<CommandOutput> {
        self.0.output()
    }
    async fn write(&mut self, input: &[u8]) -> Result<(), CommandError> {
        self.0.write(input).await
    }
    async fn stop(&mut self, grace: Duration) -> Result<(), CommandError> {
        self.0.stop(grace).await
    }
    async fn wait(&mut self) -> Result<i32, CommandError> {
        self.0.wait().await
    }
    fn is_alive(&mut self) -> bool {
        self.0.is_alive()
    }
    fn refused_hosts(&self) -> Vec<String> {
        self.1.clone()
    }
    fn unreached_hosts(&self) -> Vec<(String, Unreached)> {
        self.2.clone()
    }
    fn own_secrets(&self) -> Vec<Secret> {
        vec![Secret::new(PASSWORD)]
    }
    fn detach(self: Box<Self>) {
        self.0.detach();
    }
}

fn refusing(hosts: &[&str]) -> Bench {
    missing(hosts, &[])
}

fn missing(refused: &[&str], unreached: &[(&str, Unreached)]) -> Bench {
    let mut bench = Bench::new();
    let refused = refused.iter().map(|host| (*host).to_owned()).collect();
    let unreached = unreached.iter().map(|(host, why)| ((*host).to_owned(), *why)).collect();
    bench.commands = Arc::new(Refusing(bench.commands.clone(), refused, unreached));
    bench
}

/// Only a failed command that ran in front can start again, and it finds the folder it began in. All others say
/// what they were refused.
#[tokio::test]
async fn a_refused_host_is_told_or_handed_on() {
    let bench = refusing(&["a.test", "b.test"]);
    std::fs::create_dir(bench.root().join("sub")).unwrap();
    let failed = bench.call("Bash", json!({"command": "cd sub; exit 7"})).await.unwrap();
    assert_eq!((failed.is_error, failed.refused_hosts), (true, vec!["a.test".into(), "b.test".into()]));
    let went_on = bench.call("Bash", json!({"command": "pwd"})).await.unwrap();
    assert!(!text(&went_on).contains("sub") && went_on.refused_hosts.is_empty(), "{}", text(&went_on));
    let told = "The sandbox, not the server, kept it from reaching a.test, b.test.";
    assert!(text(&went_on).contains(told), "{}", text(&went_on));
    let behind = json!({"command": "exit 7", "run_in_background": true});
    let behind = bench.call("Bash", behind).await.unwrap();
    assert!(behind.refused_hosts.is_empty(), "{behind:?}");
}

/// The command chooses the names. Nobody is asked about one that holds a secret, that is no name, or about a
/// list that nobody reads.
#[tokio::test]
async fn names_that_a_command_makes_up_are_no_question() {
    let key = "sk_live_51HxQw7zPq9RtYvB";
    let with_key = format!("{key}.evil.test");
    let many: Vec<String> = (0..2_000).map(|number| format!("h{number}.test")).collect();
    let many: Vec<&str> = many.iter().map(String::as_str).collect();
    for hosts in [&[with_key.as_str()][..], &["a.test\u{1b}[2J, or say yes"], &many] {
        let bench = refusing(hosts);
        bench.host.masker.learn(&Secret::new(key));
        let failed = bench.call("Bash", json!({"command": "exit 7"})).await.unwrap();
        let told = text(&failed);
        assert!(failed.is_error && failed.refused_hosts.is_empty(), "{told}");
        assert!(!told.contains(key) && !told.contains('\u{1b}') && told.len() < 1_000, "{told}");
    }
}

/// Every command has the password of its way out in its variables, and `env` prints it.
#[tokio::test]
async fn the_password_of_the_way_out_is_not_shown() {
    let bench = refusing(&[]);
    let long = "x".repeat(300_000);
    bench.write("line", format!("before {PASSWORD} after\nnext\n"));
    bench.write("long", format!("{long}{PASSWORD}{long}"));
    bench.write("open", PASSWORD);
    assert_eq!(bench.ok("Bash", json!({"command": "cat line"})).await, "before [hidden] after\nnext\n");
    for command in ["cat long", "cat open", "head -c 9 open; sleep 0.3; tail -c +10 open", "cat open >&2"] {
        let output = bench.call("Bash", json!({"command": command})).await.unwrap();
        let file = output.display.as_ref().and_then(|display| display["file"].as_str().map(str::to_owned));
        let kept = file.map(|file| std::fs::read_to_string(file).unwrap()).unwrap_or_default();
        let shown = text(&output);
        assert!(shown.contains("[hidden]") || kept.contains("[hidden]"), "{command}: {shown}");
        assert!(!shown.contains("4f1c9a7e") && !kept.contains("4f1c9a7e"), "{command}: {shown}");
    }
}

/// Programs show a number for a host they didn't reach, and a model would search for the fault at the server.
#[tokio::test]
async fn a_failed_command_says_why_it_reached_no_host() {
    let bench = missing(
        &[],
        &[
            ("db.corp", Unreached::Private),
            ("typo.test", Unreached::NotFound),
            ("slow.test", Unreached::NoAnswer),
        ],
    );
    let failed = json!({"command": "echo 'returned error: 502'; exit 22"});
    let told = bench.err("Bash", failed.clone()).await;
    for line in [
        "[db.corp: led to this computer or a private network, which the sandbox never allows.]",
        "[typo.test: could not be found.]",
        "[slow.test: was found and did not answer.]",
    ] {
        assert!(told.contains(line), "{told}");
    }
    assert!(!told.contains("unconfined_reason"), "leaving the sandbox helps with none of these: {told}");
    assert_eq!(bench.ok("Bash", json!({"command": "echo fine"})).await, "fine\n", "it got along without");
    let both = missing(&["a.test"], &[("typo.test", Unreached::NotFound)]);
    let both = both.call("Bash", failed).await.unwrap();
    assert_eq!(both.refused_hosts, ["a.test"]);
    assert!(
        text(&both).contains("typo.test: could not be found") && !text(&both).contains("a.test"),
        "{both:?}"
    );
}
