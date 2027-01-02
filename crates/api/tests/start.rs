//! Programs start with what is theirs.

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
        time::Duration,
    };

    use blinkcode_api::Start as _;

    fn sh(script: &str) -> Command {
        let mut command = Command::new("sh");
        command.args(["-c", script]);
        command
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
}
