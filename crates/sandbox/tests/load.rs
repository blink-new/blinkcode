//! The limits of the sandbox in docs/performance.md. Run in the job `limits`.

#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::print_stdout, reason = "a test may panic, and its numbers are read")]

mod support;

use std::time::{Duration, Instant};

use blinkcode_api::Confinement;
use support::Ground;

/// On the virtual Mac of GitHub `sandbox-exec` alone, without a rule of ours, is most of the time.
const LIMIT: Duration = Duration::from_millis(if cfg!(target_os = "macos") { 50 } else { 15 });
/// The limit is for a computer that runs a command alone in this time. GitHub's machines differ by
/// two and three times as much, and one that starts programs slowly builds the walls slowly too.
/// It gets that much more, so what fails here is our code and not the machine.
const ALONE: Duration = Duration::from_micros(if cfg!(target_os = "macos") { 5_000 } else { 1_700 });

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
    let slower = plain.as_secs_f64() / ALONE.as_secs_f64();
    let limit = LIMIT.mul_f64(slower.max(1.0));
    println!("the limit here is {limit:?}");
    assert!(added < limit, "{added:?}");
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
