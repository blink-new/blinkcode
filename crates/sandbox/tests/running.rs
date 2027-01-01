//! The contract of a command that runs, with the sandbox and without it.

#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "a test may panic")]

mod support;

use std::time::{Duration, Instant};

use blinkcode_api::{CommandError, CommandRequest, CommandRunner, Confinement, Stream};
use support::{Ground, LONG, eventually, finish, until};

fn both(ground: &Ground) -> [Confinement; 2] {
    [Confinement::None, ground.sandbox()]
}

#[tokio::test]
async fn output_and_exit_codes_are_the_real_ones() {
    let ground = Ground::new();
    for confinement in both(&ground) {
        let run = async |command: &str| finish(ground.start(command, confinement.clone()).await).await;
        let done = run("echo out; echo err >&2; exit 3").await;
        assert_eq!((done.code, &*done.out, &*done.err), (3, "out\n", "err\n"));
        assert_eq!(run("kill -SEGV $$").await.code, 139);
        assert_eq!(run("kill -KILL $$").await.code, 137);
        assert_eq!(run("nosuchprogram").await.code, 127);
        assert_eq!(run("echo 'a  b' \"$0\" | cat").await.out.split(' ').next(), Some("a"));
    }
}

/// Item by item what a caller relies on: the first line is there while the command still runs.
#[tokio::test]
async fn output_arrives_as_it_is_printed() {
    let ground = Ground::new();
    for confinement in both(&ground) {
        let mut command = ground.start("echo first; read line; echo second $line", confinement).await;
        until(&mut command, "first\n").await;
        assert!(command.is_alive());
        command.write(b"typed\n").await.unwrap();
        until(&mut command, "second typed\n").await;
        assert_eq!(command.wait().await, Ok(0));
        assert_eq!(command.wait().await, Ok(0), "asking again gives the same");
        eventually_gone(&mut command).await;
    }
}

async fn eventually_gone(command: &mut Box<dyn blinkcode_api::RunningCommand>) {
    let end = Instant::now() + LONG;
    while command.is_alive() {
        assert!(Instant::now() < end, "it still counts as alive");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

/// STATE-023: a fast command waits for a slow reader, and nothing is lost.
#[tokio::test]
async fn output_is_complete_and_the_queue_is_bounded() {
    let ground = Ground::new();
    for confinement in both(&ground) {
        let mut command = ground.start("head -c 20000000 /dev/zero; touch done", confinement).await;
        let done = ground.project.join("done");
        let first = command.output().recv().await.unwrap();
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(!done.exists(), "20 MB went somewhere, though nobody read them");
        let mut count = first.bytes.len();
        while let Some(chunk) = command.output().recv().await {
            assert_eq!(chunk.stream, Stream::Out);
            count += chunk.bytes.len();
        }
        assert_eq!((count, command.wait().await), (20_000_000, Ok(0)));
        std::fs::remove_file(done).unwrap();
    }
}

/// SAFE-006: `server &` goes on after the shell, prints on, and ends with the command.
#[tokio::test]
async fn a_server_outlives_the_shell_that_started_it() {
    let ground = Ground::new();
    for confinement in both(&ground) {
        let beat = ground.project.join("beat");
        let server = "(while true; do echo beat; date > beat; sleep 0.05; done) & echo started";
        let mut command = ground.start(server, confinement).await;
        let ended = tokio::time::timeout(LONG, command.wait()).await.unwrap();
        assert_eq!(ended, Ok(0));
        until(&mut command, "started").await;
        for _ in 0..5 {
            until(&mut command, "beat").await;
        }
        assert!(command.is_alive());
        drop(command);
        std::fs::remove_file(&beat).unwrap();
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(!beat.exists(), "it goes on after the command was dropped");
    }
}

/// The pipe closes as soon as nothing that could print is left.
#[tokio::test]
async fn a_silent_server_does_not_hold_the_output() {
    let ground = Ground::new();
    for confinement in both(&ground) {
        let mut command = ground.start("sleep 60 >/dev/null 2>&1 & echo started", confinement).await;
        let read = async { while command.output().recv().await.is_some() {} };
        tokio::time::timeout(Duration::from_secs(20), read).await.expect("the output stays open");
        assert!(command.is_alive());
    }
}

/// AGENT-083, AGENT-084, SAFE-003
#[tokio::test]
async fn stopping_ends_all_of_it_also_what_refuses_and_when_nobody_reads() {
    let ground = Ground::new();
    for confinement in both(&ground) {
        let polite = "trap 'echo bye > said; exit 5' TERM; echo ready; while true; do sleep 0.02; done";
        let mut command = ground.start(polite, confinement.clone()).await;
        until(&mut command, "ready").await;
        command.stop(LONG).await.unwrap();
        assert_eq!(command.wait().await, Ok(5), "it may clean up, and its own exit code counts");
        assert!(ground.project.join("said").exists() && !command.is_alive());

        let deaf = "trap '' TERM; (trap '' TERM; sleep 1061) & echo ready; yes";
        let mut command = ground.start(deaf, confinement).await;
        until(&mut command, "ready").await;
        let start = Instant::now();
        command.stop(Duration::from_millis(100)).await.unwrap();
        assert!(!command.is_alive() && start.elapsed() < Duration::from_secs(2), "{:?}", start.elapsed());
        assert_eq!(tokio::time::timeout(Duration::from_secs(2), command.wait()).await.unwrap(), Ok(137));
        std::fs::remove_file(ground.project.join("said")).unwrap();
    }
}

/// In many containers nobody takes note of the end of an orphan, so it stays in the list of the
/// system for ever. It has ended all the same.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_dead_orphan_is_dead_also_when_nobody_clears_it_away() {
    // SAFETY: orphans come to this process from now on, and it never asks for them.
    assert_eq!(unsafe { libc::prctl(libc::PR_SET_CHILD_SUBREAPER, 1, 0, 0, 0) }, 0);
    let ground = Ground::new();
    let is_kept = |name: &str| {
        let id = std::fs::read_to_string(ground.project.join(name)).unwrap();
        let stat = std::fs::read_to_string(format!("/proc/{}/stat", id.trim())).unwrap_or_default();
        stat.contains(") Z ")
    };
    // One that is stopped with its shell. A shell that waits could still take note of its end, and it
    // would be gone. A program in its place never does.
    let job = "sleep 601 & echo $! > stopped; echo ready; exec sleep 602";
    let mut command = ground.start(job, Confinement::None).await;
    until(&mut command, "ready").await;
    command.stop(LONG).await.expect("it is over");
    assert!(!command.is_alive() && is_kept("stopped"));

    // One that ends by itself, after its shell. It is no server that goes on.
    let job = "(until [ -e go ]; do sleep 0.01; done) >/dev/null 2>&1 & echo $! > left; exit 0";
    let mut command = ground.start(job, Confinement::None).await;
    assert_eq!(command.wait().await, Ok(0));
    assert!(command.is_alive());
    std::fs::write(ground.project.join("go"), "").unwrap();
    eventually_gone(&mut command).await;
    assert!(is_kept("left"));
}

/// To the system it looks like one that has ended, and it still runs.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_program_whose_first_thread_has_ended_is_alive() {
    let ground = Ground::new();
    let program = "import ctypes, os, threading, time\n\
                   threading.Thread(target=time.sleep, args=(601,)).start()\n\
                   open('id', 'w').write(str(os.getpid()))\n\
                   ctypes.CDLL(None).pthread_exit(None)\n";
    std::fs::write(ground.project.join("program.py"), program).unwrap();
    let start = "python3 program.py >/dev/null 2>&1 & until [ -s id ]; do sleep 0.01; done";
    let mut command = ground.start(start, Confinement::None).await;
    assert_eq!(command.wait().await, Ok(0));
    let id = std::fs::read_to_string(ground.project.join("id")).unwrap();
    let stat = || std::fs::read_to_string(format!("/proc/{id}/stat")).unwrap_or_default();
    eventually("its first thread ends", || stat().contains(") Z ")).await;
    assert!(command.is_alive());
    command.stop(LONG).await.unwrap();
    assert!(!command.is_alive());
}

/// SAFE-007: on Linux nothing gets out of the namespace, not even a daemon in its own session.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_daemon_ends_with_its_sandbox() {
    let ground = Ground::new();
    let daemon = "setsid -f sh -c 'while true; do date > beat; sleep 0.05; done' >/dev/null 2>&1; echo ok";
    let mut command = ground.start(daemon, ground.sandbox()).await;
    assert_eq!(command.wait().await, Ok(0));
    let beat = ground.project.join("beat");
    eventually("the daemon beats", || beat.exists()).await;
    assert!(command.is_alive());
    command.stop(Duration::from_millis(50)).await.unwrap();
    assert!(!command.is_alive());
    std::fs::remove_file(&beat).unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!beat.exists());
}

#[tokio::test]
async fn detached_means_it_goes_on() {
    let ground = Ground::new();
    for confinement in both(&ground) {
        let beat = ground.project.join("beat");
        let server = "echo $$ > pid; while [ ! -e stop ]; do echo beat; date > beat; sleep 0.05; done";
        let command = ground.start(server, confinement).await;
        eventually("it beats", || beat.exists()).await;
        command.detach();
        std::fs::remove_file(&beat).unwrap();
        eventually("it beats on, also when it prints", || beat.exists()).await;
        support::write(&ground.project.join("stop"), "");
        tokio::time::sleep(Duration::from_millis(300)).await;
        for file in ["stop", "beat"] {
            std::fs::remove_file(ground.project.join(file)).unwrap();
        }
    }
}

/// However we end, nothing goes on for nobody. Only what was let go on purpose does.
#[tokio::test]
async fn a_killed_program_leaves_nothing_running() {
    if let Ok(step) = std::env::var("BLINKCODE_TEST_STEP") {
        return be_killed(&step).await;
    }
    for step in ["alone", "after its guard", "with its guard"] {
        let ground = Ground::new();
        let run = |step: &str| {
            let mut again = std::process::Command::new(std::env::current_exe().unwrap());
            again.args(["--exact", "a_killed_program_leaves_nothing_running"]);
            again.current_dir(&ground.project).env("BLINKCODE_TEST_STEP", step).output().unwrap()
        };
        let killed = run(step);
        let signal = std::os::unix::process::ExitStatusExt::signal(&killed.status);
        assert_eq!(signal, Some(libc::SIGKILL), "it never got so far: {killed:?}");
        if step == "with its guard" {
            assert!(run("next").status.success());
        }
        let beats = || std::fs::read_dir(&ground.project).unwrap().map(|file| file.unwrap());
        // Those that write their file anew within half a second.
        let who_beats = async || {
            beats().for_each(|file| drop(std::fs::remove_file(file.path())));
            tokio::time::sleep(Duration::from_millis(500)).await;
            let files = beats().filter(|file| file.metadata().is_ok_and(|about| about.is_file()));
            let mut names: Vec<_> = files.map(|file| file.file_name().into_string().unwrap()).collect();
            names.sort();
            names
        };
        // What doesn't listen gets a second before it is killed, and on a busy computer that is a long one.
        // So the state counts and not the time, twice in a row, because one beat can be late too.
        let (mut names, mut twice, start) = (Vec::new(), false, std::time::Instant::now());
        while !twice && start.elapsed() < LONG {
            let before = std::mem::replace(&mut names, who_beats().await);
            twice = names == ["free-held", "free-plain"] && before == names;
        }
        println!("{step}: it took {:?}", start.elapsed());
        ground.write("stop", "");
        assert!(twice, "{step}: only what was let go may go on, and all of it: {names:?}");
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
}

/// The sandbox is built in a few milliseconds. Whether somebody gives up in one of them or we are killed,
/// nothing half-built may stay. It would wait for ever.
#[tokio::test]
async fn a_start_that_is_not_finished_leaves_nothing() {
    let step = std::env::var("BLINKCODE_TEST_STEP").ok();
    let start = async |ground: &Ground, name: &str| {
        let runner = blinkcode_sandbox::SandboxRunner::new();
        drop(runner.start(ground.request(&format!(": {name}"), ground.sandbox())).await);
    };
    if let Some((name, after)) = step.as_deref().and_then(|step| step.split_once(' ')) {
        let ground = Ground::new();
        let after = Duration::from_micros(after.parse().unwrap());
        std::thread::spawn(move || {
            std::thread::sleep(after);
            // SAFETY: ends this process at once.
            unsafe { libc::raise(libc::SIGKILL) };
        });
        return start(&ground, name).await;
    }
    let ground = Ground::new();
    // Nobody else has this in its arguments.
    let name = |way: &str| format!("half-built-{way}-{}", std::process::id());
    let is_gone = |way: &str| {
        let found = std::process::Command::new("pgrep").args(["-f", &name(way)]).output().unwrap();
        found.status.code() == Some(1)
    };
    for step in 0..60 {
        let _ =
            tokio::time::timeout(Duration::from_micros(250 * step), start(&ground, &name("dropped"))).await;
    }
    eventually("all that nobody waited for to end", || is_gone("dropped")).await;
    for step in 0..60 {
        std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "a_start_that_is_not_finished_leaves_nothing"])
            .env("BLINKCODE_TEST_STEP", format!("{} {}", name("killed"), 400 * step))
            .output()
            .unwrap();
    }
    eventually("all of those that were killed to end", || is_gone("killed")).await;
}

/// Starts all kinds of commands, and ends without any clean-up.
async fn be_killed(step: &str) {
    let cwd = std::env::current_dir().unwrap();
    let runner = blinkcode_sandbox::SandboxRunner::new();
    let held = Confinement::Sandbox {
        writable: vec![cwd.clone()],
        unreadable: vec![],
        read_only: vec![],
        readable: vec![],
        without_variables: Vec::new(),
        unix_sockets: vec![],
        network: false,
        only_hosts: None,
        alone: false,
        local_ports: vec![],
    };
    let start = async |command: String, confinement: &Confinement| {
        let (cwd, confinement) = (cwd.clone(), confinement.clone());
        runner.start(CommandRequest { command, cwd, env: vec![], confinement, terminal: None }).await.unwrap()
    };
    if step == "next" {
        assert_eq!(start("true".into(), &Confinement::None).await.wait().await, Ok(0));
        // What it ends gets a second to do that itself.
        return tokio::time::sleep(Duration::from_millis(1500)).await;
    }
    let mut running = Vec::new();
    let mut names = Vec::new();
    for (kind, confinement) in [("plain", Confinement::None), ("held", held)] {
        let mut beat = |name: &str| {
            names.push(format!("{name}-{kind}"));
            format!("while [ ! -e stop ]; do date > {name}-{kind}; sleep 0.05; done")
        };
        let (behind, front) = (beat("behind"), beat("front"));
        running.push(start(format!("({behind}) & {front}"), &confinement).await);
        running.push(start(format!("({}) & true", beat("left")), &confinement).await);
        running.push(start(format!("trap '' TERM; {}", beat("deaf")), &confinement).await);
        // Out of the group, but not out of the sandbox of Linux.
        if cfg!(target_os = "linux") && kind == "held" {
            running.push(start(format!("setsid sh -c '{}' & true", beat("away")), &confinement).await);
        }
        start(beat("free"), &confinement).await.detach();
    }
    eventually("all to run", || names.iter().all(|name| cwd.join(name).exists())).await;
    if step.contains("guard") {
        // Nobody else has this in its arguments.
        let guard = format!("running/in[0-9]*-{}-", std::process::id());
        let ended = std::process::Command::new("pkill").args(["-KILL", "-f", &guard]).status().unwrap();
        assert!(ended.success());
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    if step == "after its guard" {
        running.push(start("true".into(), &Confinement::None).await);
    }
    // SAFETY: ends this process at once.
    unsafe { libc::raise(libc::SIGKILL) };
}

/// CX-124, SAFE-001, SAFE-069: a terminal of its own, which Ctrl-C reaches the program through.
#[tokio::test]
async fn a_terminal_is_a_real_one() {
    let ground = Ground::new();
    for confinement in both(&ground) {
        let ask = "test -t 0 && test -t 1 && stty size && echo here > /dev/tty && trap 'echo caught' INT; \
                   sh -c 'echo ready; exec sleep 1063'; read -p 'Name? ' name; echo \"Hello $name\"";
        let request = CommandRequest { terminal: Some((33, 101)), ..ground.request(ask, confinement) };
        let mut command = ground.runner.start(request).await.unwrap();
        let said = until(&mut command, "ready").await;
        assert!(said.contains("33 101") && said.contains("here"), "{said}");
        command.write(b"\x03").await.unwrap();
        let said = until(&mut command, "Name? ").await;
        assert!(said.contains("caught"), "{said}");
        command.write(b"Ada\n").await.unwrap();
        until(&mut command, "Hello Ada").await;
        assert_eq!(command.wait().await, Ok(0));
    }
}

#[tokio::test]
async fn stopping_ends_a_program_in_a_terminal() {
    let ground = Ground::new();
    for confinement in both(&ground) {
        let shell = "set -m; trap '' HUP; echo ready; sleep 1062";
        let request = CommandRequest { terminal: Some((24, 80)), ..ground.request(shell, confinement) };
        let mut command = ground.runner.start(request).await.unwrap();
        until(&mut command, "ready").await;
        command.stop(Duration::from_millis(200)).await.unwrap();
        assert!(!command.is_alive());
    }
}

/// SAFE-011, TUI-044, SAFE-010: without a terminal nothing can ask on the person's screen.
#[tokio::test]
async fn nothing_reaches_the_terminal_of_the_person() {
    let ground = Ground::new();
    for confinement in both(&ground) {
        let done = finish(ground.start("echo boom > /dev/tty", confinement).await).await;
        assert_ne!(done.code, 0, "{done:?}");
    }
}

/// SAFE-016, SAFE-065, SAFE-037
#[tokio::test]
async fn what_can_not_be_run_as_shown_is_not_run() {
    let ground = Ground::new();
    let request = ground.request("printf a\0b", Confinement::None);
    assert!(matches!(ground.runner.start(request).await, Err(CommandError::Start(_))));
    let mut request = ground.request("touch made", Confinement::None);
    request.env = vec![("A".into(), "b\0c".into())];
    assert!(ground.runner.start(request.clone()).await.is_err());
    (request.env, request.cwd) = (vec![], ground.root.join("gone"));
    let Err(CommandError::Start(why)) = ground.runner.start(request).await else { panic!("it ran") };
    assert!(why.contains("there is no folder") && !ground.project.join("made").exists(), "{why}");
}

/// SAFE-064: a command that is too long for the system is an error, not a hang.
#[tokio::test]
async fn a_command_that_is_too_long_fails_clearly() {
    let ground = Ground::new();
    for confinement in both(&ground) {
        let request = ground.request(&format!(": {}", "x".repeat(4_000_000)), confinement);
        let error = ground.runner.start(request).await.err().expect("it can't start").to_string();
        assert!(error.to_lowercase().contains("too long"), "{error}");
    }
}

/// SAFE-004, SAFE-145: the memory of a crashed program is not written to the disk.
#[tokio::test]
async fn no_core_files() {
    let mut limit = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
    // SAFETY: reads and sets a limit of this process, which is only this test.
    unsafe {
        libc::getrlimit(libc::RLIMIT_CORE, &raw mut limit);
        limit.rlim_cur = limit.rlim_max;
        libc::setrlimit(libc::RLIMIT_CORE, &raw const limit);
    }
    let plain = std::process::Command::new("bash").args(["-c", "ulimit -c"]).output().unwrap();
    if plain.stdout == b"0\n" {
        assert!(std::env::var_os("CI").is_none(), "this proves nothing where nothing may write one");
    }
    let ground = Ground::new();
    for confinement in both(&ground) {
        let done = finish(ground.start("ulimit -c", confinement).await).await;
        assert_eq!(done.out, "0\n");
    }
}

/// SAFE-080, MODEL-301, F-0482: keys stay out of the environment.
#[tokio::test]
async fn keys_are_not_in_the_environment() {
    // SAFETY: nothing else runs in this process yet.
    unsafe {
        std::env::set_var("SERVICE_API_KEY", "SECRET");
        std::env::set_var("BLINK_LOGIN", "SECRET");
        std::env::set_var("HARMLESS", "kept");
    }
    let plain = std::process::Command::new("env").output().unwrap();
    assert!(String::from_utf8_lossy(&plain.stdout).contains("SECRET"));
    let ground = Ground::new();
    for confinement in both(&ground) {
        let done = finish(ground.start("env", confinement).await).await;
        assert!(!done.out.contains("SECRET") && done.out.contains("HARMLESS=kept"), "{}", done.out);
    }
}

/// SAFE-012, SAFE-013, SAFE-014: neither the person's shell nor its profile takes part.
#[tokio::test]
async fn the_shell_is_a_plain_one() {
    // SAFETY: nothing else runs in this process yet.
    unsafe { std::env::set_var("SHELL", "/no such/fish") };
    let ground = Ground::new();
    for profile in [".zshrc", ".zshenv", ".bashrc", ".profile", ".bash_profile"] {
        support::write(&ground.home.join(profile), "echo SECRET; sleep 5");
    }
    for confinement in both(&ground) {
        let start = Instant::now();
        let done = finish(ground.start("[[ a == a ]] && echo \"$PWD\"", confinement).await).await;
        assert_eq!(done.ok(), format!("{}\n", ground.project.display()));
        assert!(start.elapsed() < Duration::from_secs(4));
    }
}
