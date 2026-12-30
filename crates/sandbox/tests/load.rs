//! The limits of the sandbox in docs/performance.md. Run in the job `limits`.

#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::print_stdout, reason = "a test may panic, and its numbers are read")]

mod support;

use std::time::{Duration, Instant};

use blinkcode_api::Confinement;
use support::Ground;

/// The virtual Mac of GitHub takes three to four times as long as a real one for each part of it:
/// `sandbox-exec` alone, without a rule of ours, is most of the time. Its Linux machines differ
/// too: the same program adds 6 to 9 ms on those with an Intel processor, and 11 to 14 ms on AMD,
/// where each place that bubblewrap binds takes three times as long.
const LIMIT: Duration = Duration::from_millis(if cfg!(target_os = "macos") { 50 } else { 15 });

/// In a project with the usual files, and with everything there is to hide and to protect.
#[tokio::test]
#[ignore = "measures time"]
async fn the_sandbox_adds_little_to_a_command() {
    let ground = Ground::new();
    ground.without("git init -q . && mkdir .claude").await.ok();
    for file in
        [".ssh/id", ".aws/credentials", ".netrc", ".npmrc", ".config/gh/hosts.yml", ".docker/config.json"]
    {
        support::write(&ground.home.join(file), "x");
    }
    let mut times = [Vec::new(), Vec::new()];
    // By turns, so that other work on the computer slows both alike.
    for _ in 0..60 {
        for (times, confinement) in times.iter_mut().zip([Confinement::None, ground.sandbox()]) {
            let start = Instant::now();
            support::finish(ground.start("true", confinement).await).await.ok();
            times.push(start.elapsed());
        }
    }
    let middle = |times: &mut Vec<Duration>| {
        times.sort();
        times[times.len() / 2]
    };
    let [plain, confined] = times.each_mut().map(middle);
    let added = confined.saturating_sub(plain);
    println!("a command takes {plain:?}, in the sandbox {confined:?}: {added:?} more");
    assert!(added < LIMIT, "{added:?}");
}

#[tokio::test]
#[ignore = "moves a gigabyte"]
async fn a_gigabyte_passes() {
    const SIZE: usize = 1 << 30;
    let ground = Ground::new();
    let start = Instant::now();
    let mut command = ground.start(&format!("head -c {SIZE} /dev/zero"), ground.sandbox()).await;
    let mut count = 0;
    while let Some(chunk) = command.output().recv().await {
        count += chunk.bytes.len();
    }
    let time = start.elapsed();
    println!("1 GB in {time:?}");
    assert!(count == SIZE && time < Duration::from_secs(10), "{count} bytes in {time:?}");
}
