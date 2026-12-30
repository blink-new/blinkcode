//! What our own code adds to each model call. The limit is in docs/performance.md.

mod support;

use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use blinkcode_api::ToolOutput;
use blinkcode_protocol::TurnOutcome;
use support::*;

/// 1,000 calls with results of 4 KB: a history of 2,000 messages and 4 MB at the end.
const CALLS: usize = 1_000;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn our_own_time_for_a_call_stays_small_in_a_long_session() {
    let finished: Arc<Mutex<Vec<Instant>>> = Arc::default();
    let times = Arc::clone(&finished);
    let tool = FakeTool::new("Read", move |_, _| {
        times.lock().unwrap().push(Instant::now());
        Ok(ToolOutput::text("let total = items.iter().map(|item| item.price).sum::<f64>();\n".repeat(64)))
    });
    let calls = (0..CALLS).map(|n| call(&[("c", "Read", &format!("{{\"offset\":{n}}}"))]));
    let mut stage = Stage::new(calls.chain([say("done")])).with(tool.reads());
    stage.info.context_window = 100_000_000;
    let session = stage.start();
    session.send(prompt_of("go")).await;
    let limit = Duration::from_secs(50);
    let events = tokio::time::timeout(limit, until_turn_ends(&session)).await.unwrap();
    assert_eq!(outcome(&events), TurnOutcome::Done);
    let asked = stage.model.asked_at.lock().unwrap();
    let finished = finished.lock().unwrap();
    // From the end of a tool to the next request: permission, events, history and request.
    let mut own: Vec<Duration> =
        finished.iter().zip(&asked[1..]).map(|(tool, asked)| *asked - *tool).collect();
    let last = own.split_off(CALLS - 100);
    let median = |times: &[Duration]| {
        let mut sorted = times.to_vec();
        sorted.sort_unstable();
        sorted[sorted.len() / 2]
    };
    println!("own time: median {:?}, with 2,000 messages {:?}", median(&own), median(&last));
    assert!(
        median(&last) < Duration::from_millis(5),
        "{:?} for a call at the end of a long session",
        median(&last)
    );
}
