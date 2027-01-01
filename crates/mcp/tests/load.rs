//! The extreme cases, with limits. Run on an optimised build:
//! `cargo nextest run -p blinkcode-mcp --cargo-profile limits --run-ignored only -E 'binary(load)'`
#![allow(clippy::unwrap_used, reason = "a test may panic")]

mod support;

use std::time::{Duration, Instant};

use blinkcode_mcp::Scope;
use serde_json::json;
use support::{
    Bench,
    web::{Reply, Web, plain},
};

/// Starting is on the way to the first prompt, and asking for the tools is on the way of every
/// request. Both with 50 servers, of which none answers.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "measures time"]
async fn fifty_silent_servers_cost_nothing() {
    let bench = Bench::idle(|_| {});
    for number in 0..50 {
        bench.settings.set(Scope::User, &format!("s{number}"), Some(bench.server("silent")));
    }
    let start = Instant::now();
    bench.mcp.start();
    let started = start.elapsed();
    let start = Instant::now();
    bench.tools.update();
    bench.tools.tools();
    let asked = start.elapsed();
    assert!(started < Duration::from_millis(10), "start took {started:?}");
    assert!(asked < Duration::from_millis(5), "the tools took {asked:?}");
    let start = Instant::now();
    bench.mcp.shutdown().await;
    assert!(start.elapsed() < Duration::from_secs(2), "the end took {:?}", start.elapsed());
}

/// SAFE-191: 10,000 tools with 1 KB each, on two pages and more.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "measures time"]
async fn ten_thousand_tools_stay_quick() {
    let web = Web::new(|request| {
        let message = request.json();
        if message["method"] != "tools/list" {
            return plain(request);
        }
        let page: usize = message["params"]["cursor"].as_str().map_or(0, |cursor| cursor.parse().unwrap());
        let tools: Vec<_> = (page * 1000..(page + 1) * 1000)
            .map(|n| json!({"name": format!("tool_{n}"), "description": "x".repeat(1000), "inputSchema": {"type": "object"}}))
            .collect();
        let mut result = json!({"tools": tools});
        if page < 9 {
            result["nextCursor"] = json!((page + 1).to_string());
        }
        Reply::Json(json!({"jsonrpc": "2.0", "id": message["id"], "result": result}))
    })
    .await;
    let bench = Bench::idle(|_| {});
    bench.settings.set(Scope::User, "web", Some(json!({"type": "http", "url": web.url("/")})));
    bench.mcp.start();
    let status = bench.connected("web").await;
    assert_eq!(status.tools.len(), 2_000, "the rest is of no use to anybody");
    let start = Instant::now();
    let note = bench.tools.update().unwrap();
    let first = start.elapsed();
    assert!(note.len() < 20_000);
    let start = Instant::now();
    for _ in 0..100 {
        assert_eq!(bench.tools.update(), None);
    }
    let again = start.elapsed() / 100;
    let start = Instant::now();
    assert_eq!(bench.tools.find("tool_1999")[0].spec().name, "mcp__web__tool_1999");
    let search = start.elapsed();
    println!("first {first:?}, then {again:?}, search {search:?}");
    assert!(first < Duration::from_millis(50), "{first:?}");
    assert!(again < Duration::from_millis(5), "{again:?}");
    assert!(search < Duration::from_millis(50), "{search:?}");
}
