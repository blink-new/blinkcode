//! Programs start with what is theirs, and nobody waits for what they leave behind.

#![allow(clippy::unwrap_used, reason = "a test may panic")]

use std::path::Path;

/// Clippy forbids every other way to start a program, where a crate asks for that.
#[test]
fn every_crate_asks_for_the_check() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut roots = Vec::new();
    for one in crates.read_dir().unwrap() {
        let source = one.unwrap().path().join("src");
        roots.extend(["lib.rs", "main.rs"].map(|name| source.join(name)));
        roots.extend(source.join("bin").read_dir().into_iter().flatten().map(|file| file.unwrap().path()));
    }
    // It is only there for tests.
    roots.retain(|root| root.is_file() && !root.components().any(|part| part.as_os_str() == "testkit"));
    assert!(roots.len() > 15, "{roots:?}");
    for root in roots {
        let text = std::fs::read_to_string(&root).unwrap();
        let asks = text.contains("\n#![cfg_attr(not(test), deny(clippy::disallowed_methods))]\n")
            || text.starts_with("#![cfg_attr(not(test), deny(clippy::disallowed_methods))]\n");
        assert!(asks, "{} doesn't ask for it", root.display());
    }
}

#[cfg(unix)]
mod unix {
    use std::{
        io::Read as _,
        process::{Command, Stdio},
        sync::atomic::{AtomicBool, Ordering},
        time::{Duration, Instant},
    };

    use blinkcode_api::{Start as _, output, output_of, output_within};

    /// Only to catch a wait that never ends.
    const HANGS: Duration = Duration::from_secs(60);
    /// It goes on for longer than anybody here waits, with the output of the program in its hand.
    const STAYS: &str = "sleep 120 & echo $!";

    fn sh(script: &str) -> Command {
        let mut command = Command::new("sh");
        command.args(["-c", script]);
        command
    }

    fn piped(script: &str) -> tokio::process::Command {
        let mut command = tokio::process::Command::from(sh(script));
        command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        command
    }

    /// Ends what stayed, whose number is the last line.
    fn end(printed: &[u8]) {
        let printed = String::from_utf8_lossy(printed);
        let number = printed.lines().last().unwrap();
        assert!(
            sh(&format!("kill {number}")).status().unwrap().success(),
            "it had ended, so this shows nothing"
        );
    }

    /// On a Mac a pipe and a socket can be inherited for a moment after they were opened. A server that started in that
    /// moment held the pipe of a Git, and the first prompt stood still for ever.
    #[test]
    fn nobody_gets_what_isnt_theirs() {
        let done = AtomicBool::new(false);
        let others = |open: fn()| {
            while !done.load(Ordering::Relaxed) {
                open();
            }
        };
        let has = || {
            let mut command = sh("echo /dev/fd/*");
            command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
            let mut child = command.start().unwrap();
            let mut said = String::new();
            child.stdout.take().unwrap().read_to_string(&mut said).unwrap();
            child.wait().unwrap();
            said
        };
        // Whoever runs the tests may have left something open for all. On a Mac not even that gets through.
        let alone = has();
        assert!(!cfg!(target_os = "macos") || alone.split_whitespace().count() <= 4, "{alone}");
        let start = || (0..60).for_each(|_| assert_eq!(has(), alone, "it got more than its own"));
        std::thread::scope(|scope| {
            scope.spawn(|| others(|| drop(std::io::pipe())));
            scope.spawn(|| {
                others(|| {
                    drop(std::os::unix::net::UnixStream::pair());
                    std::thread::sleep(Duration::from_micros(50));
                });
            });
            let starters: Vec<_> = (0..4).map(|_| scope.spawn(start)).collect();
            let ends: Vec<_> = starters.into_iter().map(|one| one.join()).collect();
            done.store(true, Ordering::Relaxed);
            for one in ends {
                one.unwrap();
            }
        });
    }

    /// Also with more open than anybody usually has. Each of these would be handed on.
    #[test]
    fn nobody_gets_what_isnt_theirs_of_very_many() {
        use rustix::process::{Resource, Rlimit, getrlimit, setrlimit};

        let before = getrlimit(Resource::Nofile);
        let wanted = before.maximum.map_or(4_000, |most| most.min(4_000));
        setrlimit(Resource::Nofile, Rlimit { current: Some(wanted), maximum: before.maximum }).unwrap();
        let open: Vec<_> = (100..wanted).map_while(|_| std::fs::File::open("/dev/null").ok()).collect();
        assert!(open.len() > 1_500, "only {} could be opened", open.len());
        for file in &open {
            rustix::io::fcntl_setfd(file, rustix::io::FdFlags::empty()).unwrap();
        }
        let done = output_within(&mut sh("echo /dev/fd/*"), None, HANGS).unwrap().unwrap();
        let has = String::from_utf8(done.stdout).unwrap().split_whitespace().count();
        // Elsewhere everybody marks their own when they open it, and here nobody did.
        assert_eq!(has <= 4, cfg!(target_os = "macos"), "it got {has}");
    }

    #[test]
    fn what_stays_behind_keeps_no_thread_waiting() {
        let began = Instant::now();
        let done = output_within(&mut sh(&format!("echo said; echo why >&2; {STAYS}")), None, HANGS);
        let done = done.unwrap().unwrap();
        end(&done.stdout);
        assert!(done.status.success() && done.stdout.starts_with(b"said\n"), "{done:?}");
        assert_eq!(done.stderr, b"why\n");
        assert!(began.elapsed() < HANGS, "{:?}", began.elapsed());
    }

    #[tokio::test]
    async fn what_stays_behind_keeps_no_task_waiting() {
        let mut command = piped(&format!("echo said; echo why >&2; {STAYS}"));
        let done = tokio::time::timeout(HANGS, output(&mut command)).await.expect("it waits").unwrap();
        end(&done.stdout);
        assert!(done.status.success() && done.stdout.starts_with(b"said\n"), "{done:?}");
        assert_eq!(done.stderr, b"why\n");
    }

    /// All that the program wrote itself is there, also when it ends in the middle of a full pipe and somebody else
    /// holds that open.
    #[tokio::test(flavor = "multi_thread")]
    async fn nothing_it_wrote_itself_is_lost() {
        let script = format!("head -c 3000000 /dev/zero; echo; {STAYS}");
        let of_a_thread = {
            let script = script.clone();
            move || output_within(&mut sh(&script), None, HANGS).unwrap().unwrap().stdout
        };
        let of_a_thread = tokio::task::spawn_blocking(of_a_thread).await.unwrap();
        let of_a_task = output(&mut piped(&script)).await.unwrap().stdout;
        for printed in [of_a_thread, of_a_task] {
            end(&printed);
            assert_eq!(printed.iter().take_while(|byte| **byte == 0).count(), 3_000_000);
        }
    }

    /// One that writes for ever holds nobody up either. It ends by itself when nobody reads any more.
    #[tokio::test]
    async fn what_stays_behind_and_writes_keeps_nobody_waiting() {
        let of_a_thread = || output_within(&mut sh("yes &"), None, HANGS).unwrap().unwrap().stdout;
        assert!(!tokio::task::spawn_blocking(of_a_thread).await.unwrap().is_empty());
        let child = piped("yes &").start().unwrap();
        let done = tokio::time::timeout(HANGS, output_of(child, 1000)).await.expect("it waits").unwrap();
        assert!(done.stdout.len() <= 1000, "{}", done.stdout.len());
    }

    #[tokio::test]
    async fn more_than_is_wanted_is_thrown_away() {
        let child = piped("head -c 1000000 /dev/zero; echo end >&2; exit 3").start().unwrap();
        let done = tokio::time::timeout(HANGS, output_of(child, 10)).await.expect("it waits").unwrap();
        assert_eq!((done.status.code(), done.stdout.len(), &*done.stderr), (Some(3), 10, &b"end\n"[..]));
    }

    #[test]
    fn what_takes_too_long_is_ended() {
        let time = Duration::from_millis(50);
        assert!(output_within(&mut sh("exec sleep 120"), None, time).unwrap().is_none());
    }

    #[test]
    fn what_it_reads_arrives() {
        let text = vec![b'x'; 500_000];
        let done = output_within(&mut sh("cat"), Some(text.clone()), HANGS).unwrap().unwrap();
        assert!(done.stdout == text, "{} bytes", done.stdout.len());
    }
}
