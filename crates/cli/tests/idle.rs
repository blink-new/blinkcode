//! What an open session takes while nobody does anything. On a laptop without its plug somebody pays for that.
#![allow(clippy::unwrap_used, reason = "a test that can't start its program should fail")]

mod support;

use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use blinkcode_testkit::{FakeModel, Key, Reply, look::is_idle};
use serde_json::json;
use support::{person::*, *};
use tokio::net::TcpListener;

/// What the start itself takes isn't meant.
const START: Duration = Duration::from_secs(5);
const MINUTE: Duration = Duration::from_secs(60);
/// So often may all threads of the program together wake in a minute.
#[cfg(target_os = "linux")]
const MOST_WAKES: u64 = 30;

/// How often its threads went to sleep so far, by what they are called.
#[cfg(target_os = "linux")]
fn sleeps(terminal: &blinkcode_testkit::Terminal) -> std::collections::BTreeMap<String, u64> {
    let threads = std::fs::read_dir(format!("/proc/{}/task", terminal.process_id().unwrap())).unwrap();
    let count = |thread: std::fs::DirEntry| {
        let status = std::fs::read_to_string(thread.path().join("status")).ok()?;
        let field = |name: &str| status.lines().find_map(|line| line.strip_prefix(name)).map(str::trim);
        let id = thread.file_name().to_string_lossy().into_owned();
        Some((format!("{id} {}", field("Name:")?), field("voluntary_ctxt_switches:")?.parse().ok()?))
    };
    threads.flatten().filter_map(count).collect()
}

#[cfg(target_os = "linux")]
#[track_caller]
fn assert_slept(before: &std::collections::BTreeMap<String, u64>, terminal: &blinkcode_testkit::Terminal) {
    let woke = sleeps(terminal).into_iter().filter_map(|(thread, now)| {
        let times = now - before.get(&thread).copied().unwrap_or(0);
        (times > 0).then_some((thread, times))
    });
    let woke: Vec<(String, u64)> = woke.collect();
    assert!(woke.iter().map(|(_, times)| times).sum::<u64>() <= MOST_WAKES, "in a minute: {woke:?}");
}

/// Three sessions in which something is missing: the list of models never came, the server that has the model doesn't
/// run, and nobody knows about the account, which a card says. Left alone, none of them looks for it. Who opens the list, or comes back to the terminal, gets a new look.
#[tokio::test(flavor = "multi_thread")]
async fn an_empty_prompt_asks_nobody_and_sleeps() {
    let later = || Reply::error(503, json!("Later."));
    let stage = Stage::new([]).await;
    stage.model.route("/api/v1/ai/models", later());
    let here = FakeModel::start([]).await.unwrap();
    here.route("/v1/models", later());
    let without_list = open(&stage, ASKS, &[("OLLAMA_HOST", here.url())]);
    without_list.wait_until("an empty prompt", is_idle).unwrap();

    // No system gives such a port to a connection of its own, so nobody else is there meanwhile.
    let place = format!("127.0.0.1:{}", 20_000 + std::process::id() % 10_000);
    let other = Stage::new([]).await;
    let without_server = open(&other, &["--model", "ollama:qwen3.5"], &[("OLLAMA_HOST", &place)]);
    let says_so = |screen: &str| is_idle(screen) && screen.contains("Ollama isn't running");
    without_server.wait_until("the line about the server", says_so).unwrap();
    // It runs from now on, and nobody has told the program.
    let server = TcpListener::bind(&place).await.unwrap();
    let visits = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&visits);
    tokio::spawn(async move {
        while server.accept().await.is_ok() {
            counted.fetch_add(1, Ordering::SeqCst);
        }
    });

    let third = Stage::new([]).await;
    third.model.route("/api/v1/ai/key", later());
    let with_card = open(&third, ASKS, &[]);
    with_card.wait_for("Blink can't be reached").unwrap();

    tokio::time::sleep(START).await;
    let asked = || {
        let paths = [&stage.model, &here, &other.model, &third.model]
            .map(|one| one.requests().into_iter().map(|request| request.path).collect::<Vec<_>>());
        (paths, visits.load(Ordering::SeqCst))
    };
    let before = asked();
    #[cfg(target_os = "linux")]
    let slept = [&without_list, &without_server, &with_card].map(sleeps);
    tokio::time::sleep(MINUTE).await;
    assert_eq!(asked(), before, "nobody is asked anything");
    #[cfg(target_os = "linux")]
    for (before, terminal) in slept.iter().zip([&without_list, &without_server, &with_card]) {
        assert_slept(before, terminal);
    }

    // Somebody wants to know it now.
    here.route("/v1/models", Reply::json(json!({"data": [{"id": "of-today"}]})));
    without_list.type_text("/model of-today").unwrap();
    without_list.wait_for_marked("ollama:of-today").unwrap();
    without_list.press(Key::Escape).unwrap();
    without_server.send(b"\x1b[O\x1b[I").unwrap();
    without_server.wait_until("a look at the server", |_| visits.load(Ordering::SeqCst) > before.1).unwrap();
}
