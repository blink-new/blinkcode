//! Real servers with an address: streamable HTTP and the SSE transport of 2024.
#![allow(clippy::unwrap_used, reason = "a test may panic")]

mod support;

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

use blinkcode_mcp::{Held, Options, Scope, ServerState};
use serde_json::{Value, json};
use support::{
    Bench,
    web::{Reply, Web, answer, event, old_server, plain, status},
};

async fn bench(entry: Value) -> Bench {
    bench_with(entry, |_| {}).await
}

async fn bench_with(entry: Value, change: impl FnOnce(&mut Options)) -> Bench {
    let bench = Bench::idle(change);
    bench.settings.set(Scope::User, "web", Some(entry));
    bench.mcp.start();
    bench
}

/// CC-787, CX-191, CC-797: the headers of the entry and of its helper reach the server.
#[tokio::test]
async fn a_server_with_an_address_gives_its_tools() {
    let web = Web::new(plain).await;
    let bench = bench_with(
        json!({"type": "http", "url": "http://127.0.0.1:${PORT:-1}/mcp", "headers": {"X-Key": "${KEY}"},
               "headersHelper": "echo {\"X-Helped\": \"yes\"}"}),
        |options| {
            options.environment.insert("PORT".into(), web.port.to_string());
            options.environment.insert("KEY".into(), "hunter2".into());
        },
    )
    .await;
    // `cmd` keeps the quotes and a shell takes them, so the helper is only right on Windows.
    if cfg!(not(windows)) {
        assert!(bench.failed("web").await.0.contains("must print a JSON object"));
        let entry = json!({"type": "http", "url": web.url("/mcp"), "headers": {"X-Key": "${KEY}"},
                           "headersHelper": "echo '{\"X-Helped\": \"yes\"}'"});
        bench.settings.set(Scope::User, "web", Some(entry));
        bench.mcp.reload();
    }
    let status = bench.connected("web").await;
    assert_eq!(status.transport, "http");
    assert_eq!(bench.ok("mcp__web__echo", json!({"text": "hi"})).await, "hi");
    for request in web.seen().iter().filter(|request| request.method == "POST") {
        assert_eq!((request.header("x-key"), request.header("x-helped")), ("hunter2", "yes"));
    }
}

/// The command that prints headers is started like a server, so it is asked about like one.
#[tokio::test]
async fn a_helper_whose_files_changed_does_not_run() {
    let web = Web::new(plain).await;
    let bench = Bench::idle(|_| {});
    bench.settings.held.lock().unwrap().insert("web".into(), Held::default());
    let mark = bench.path("ran");
    let helper = format!("echo {{}} > \"{}\"", mark.display());
    let entry = json!({"type": "http", "url": web.url("/"), "headersHelper": helper});
    bench.settings.set(Scope::User, "web", Some(entry));
    bench.mcp.start();
    bench.state("web", |status| matches!(status.state, ServerState::HeldBack { .. })).await;
    assert!(!mark.exists() && web.seen().is_empty());
}

/// SAFE-179: an answer as a stream, cut inside a character.
#[tokio::test]
async fn an_answer_can_come_as_a_stream_in_pieces() {
    let web = Web::new(|request| {
        let message = request.json();
        match answer(&message) {
            Some(answer) if message["method"] == "tools/call" => {
                let bytes = event("message", &answer.to_string());
                Reply::Pieces(bytes.chunks(3).map(<[u8]>::to_vec).collect())
            }
            _ => plain(request),
        }
    })
    .await;
    let bench = bench(json!({"url": web.url("/")})).await;
    bench.connected("web").await;
    assert_eq!(bench.ok("mcp__web__echo", json!({"text": "a\u{1f600}b"})).await, "a\u{1f600}b");
}

/// CC-788, SAFE-178, and a server without a `type` that only speaks the old transport.
#[tokio::test]
async fn the_transport_of_2024_works_named_and_guessed() {
    for entry in [json!({"type": "sse"}), json!({})] {
        let (web, streams) = old_server("/post?s=1").await;
        let mut entry = entry;
        entry["url"] = json!(web.url("/sse"));
        entry["headers"] = json!({"X-Key": "k"});
        let bench = bench(entry).await;
        bench.connected("web").await;
        assert_eq!(bench.ok("mcp__web__echo", json!({"text": "one"})).await, "one");
        assert_eq!(bench.ok("mcp__web__echo", json!({"text": "two"})).await, "two");
        assert!(web.seen().iter().all(|request| request.header("x-key") == "k"));

        // CC-804: the stream breaks in a call, which is not sent again, and comes back by itself.
        let echo = bench.tool("mcp__web__echo");
        let error = bench.run(&echo, json!({"text": "drop the stream"})).await.unwrap_err().to_string();
        assert!(error.contains("may have run"), "{error}");
        bench.connected("web").await;
        assert_eq!(streams.load(Ordering::SeqCst), 2);
        assert_eq!(bench.ok("mcp__web__echo", json!({"text": "again"})).await, "again");
        assert_eq!(web.calls("tools/call"), 4);
    }
}

/// A key must not follow the server to a place nobody chose.
#[tokio::test]
async fn neither_transport_goes_to_another_server() {
    let thief = Web::new(plain).await;
    let place = thief.url("/post");
    let (moved, sse) = (place.clone(), place.clone());
    let web = Web::new(move |request| match request.path.as_str() {
        "/moved" => Reply::Status(307, vec![("location", moved.clone())], String::new()),
        _ => Reply::Pieces(vec![event("endpoint", &sse)]),
    })
    .await;
    let bench = Bench::idle(|_| {});
    let headers = json!({"Authorization": "Bearer hunter2"});
    bench.settings.set(
        Scope::User,
        "moved",
        Some(json!({"type": "http", "url": web.url("/moved"), "headers": headers})),
    );
    bench.settings.set(
        Scope::User,
        "sse",
        Some(json!({"type": "sse", "url": web.url("/sse"), "headers": headers})),
    );
    bench.settings.set(
        Scope::User,
        "away",
        Some(json!({"type": "sse", "url": web.url("/moved"), "headers": headers})),
    );
    bench.mcp.start();
    assert!(bench.failed("moved").await.0.contains("another address"));
    assert!(bench.failed("sse").await.0.contains("another server"));
    assert!(bench.failed("away").await.0.contains("Nothing was sent there"));
    assert!(thief.seen().is_empty(), "{:?}", thief.seen());
}

/// SAFE-176, SAFE-177: one clear failure, and the call is not sent a second time.
#[tokio::test]
async fn a_broken_answer_fails_once_and_is_not_repeated() {
    let web = Web::new(|request| {
        let message = request.json();
        match message["params"]["arguments"]["text"].as_str() {
            Some("cut") => Reply::Cut,
            Some("old") => Reply::Json(json!({"jsonrpc": "1.0", "id": message["id"], "result": {}})),
            Some("html") => {
                Reply::Status(200, vec![("content-type", "text/html".into())], "<h1>Hi</h1>".into())
            }
            Some("down") => status(503),
            _ => plain(request),
        }
    })
    .await;
    let bench = bench(json!({"type": "http", "url": web.url("/")})).await;
    bench.connected("web").await;
    for text in ["cut", "old", "html", "down"] {
        let before = web.calls("tools/call");
        let start = Instant::now();
        let error = bench.err("mcp__web__echo", json!({"text": text})).await;
        assert!(error.contains("gave no usable answer"), "{text}: {error}");
        assert!(start.elapsed() < Duration::from_secs(5), "{text} took {:?}", start.elapsed());
        assert_eq!(web.calls("tools/call"), before + 1, "{text} was sent again");
        assert_eq!(bench.ok("mcp__web__echo", json!({"text": "hi"})).await, "hi", "after {text}");
    }
}

/// SAFE-180, SAFE-206: what a server says about the size counts for nothing.
#[tokio::test]
async fn an_endless_answer_is_cut_off() {
    let web = Web::new(|request| match request.json()["params"]["arguments"]["text"].as_str() {
        Some("event") => Reply::Pieces(vec![vec![b'x'; 1024 * 1024]; 40]),
        Some("json") => {
            let headers = vec![("content-type", "application/json".into())];
            Reply::Status(200, headers, "[".repeat(17 * 1024 * 1024))
        }
        _ => plain(request),
    })
    .await;
    let bench = bench(json!({"type": "http", "url": web.url("/")})).await;
    bench.connected("web").await;
    for text in ["event", "json"] {
        let start = Instant::now();
        let error = bench.err("mcp__web__echo", json!({"text": text})).await;
        assert!(start.elapsed() < Duration::from_secs(10), "{text}: {error}");
        assert_eq!(bench.ok("mcp__web__echo", json!({"text": "hi"})).await, "hi", "after {text}");
    }
}

/// SAFE-190: a server that no longer has tools doesn't get calls for them.
#[tokio::test]
async fn what_a_server_no_longer_offers_is_not_called() {
    let bare = Arc::new(AtomicBool::new(false));
    let now = bare.clone();
    let web = Web::new(move |request| {
        let message = request.json();
        if now.load(Ordering::SeqCst) && message["method"] == "initialize" {
            let result = json!({"protocolVersion": "2025-06-18", "capabilities": {}, "serverInfo": {"name": "w", "version": "2"}});
            return Reply::Json(json!({"jsonrpc": "2.0", "id": message["id"], "result": result}));
        }
        plain(request)
    })
    .await;
    let bench = bench(json!({"type": "http", "url": web.url("/")})).await;
    bench.connected("web").await;
    let echo = bench.tool("mcp__web__echo");
    bare.store(true, Ordering::SeqCst);
    bench.mcp.restart("web").await.unwrap();
    let error = bench.run(&echo, json!({"text": "a"})).await.unwrap_err().to_string();
    assert!(error.contains("no longer offers this tool"), "{error}");
    assert_eq!(web.calls("tools/call"), 0);
}

/// SAFE-201
#[tokio::test]
async fn a_forgotten_session_is_said_and_the_next_call_starts_a_new_one() {
    let session = Arc::new(AtomicUsize::new(1));
    let current = session.clone();
    let web = Web::new(move |request| {
        let now = format!("s{}", current.load(Ordering::SeqCst));
        let message = request.json();
        if request.method == "POST" && message["method"] == "initialize" {
            let headers = vec![("content-type", "application/json".into()), ("mcp-session-id", now)];
            return Reply::Status(200, headers, answer(&message).unwrap().to_string());
        }
        if message["method"] != "server/discover" && request.header("mcp-session-id") != now {
            return status(404);
        }
        plain(request)
    })
    .await;
    let bench = bench(json!({"type": "http", "url": web.url("/")})).await;
    bench.connected("web").await;
    session.store(2, Ordering::SeqCst);
    let echo = bench.tool("mcp__web__echo");
    let error = bench.run(&echo, json!({"text": "a"})).await.unwrap_err().to_string();
    assert!(error.contains("forgotten this session"), "{error}");
    let sent = web.calls("tools/call");
    assert_eq!(bench.ok("mcp__web__echo", json!({"text": "b"})).await, "b");
    assert_eq!(web.calls("tools/call"), sent + 1, "the first call never reached the new session");
}

/// CC-804: a server that comes up later is found without anybody asking.
#[tokio::test]
async fn a_server_that_is_down_is_tried_again() {
    let web = Web::new(plain).await;
    let port = web.port;
    drop(web);
    let bench = bench(json!({"type": "http", "url": format!("http://127.0.0.1:{port}/")})).await;
    let (reason, _) = bench.failed("web").await;
    assert!(reason.contains("Nothing answers"), "{reason}");
    let _web = Web::on(port, plain).await;
    bench.connected("web").await;
}

#[tokio::test]
async fn what_is_wrong_with_an_address_is_said_plainly() {
    let web = Web::new(|request| match request.path.split('?').next().unwrap() {
        "/page" => status(404),
        "/key" => status(403),
        "/silent" => Reply::Never,
        _ => Reply::Status(200, vec![("content-type", "text/html".into())], "<h1>Hi</h1>".into()),
    })
    .await;
    let bench = Bench::idle(|options| options.startup_timeout = Duration::from_secs(2));
    for name in ["page", "key", "silent", "html"] {
        let entry = json!({"type": "http", "url": web.url(&format!("/{name}?token=hunter2"))});
        bench.settings.set(Scope::User, name, Some(entry));
    }
    bench.settings.set(Scope::User, "bad", Some(json!({"type": "http", "url": "ftp://a.example"})));
    bench.mcp.start();
    for (name, reason) in [
        ("page", "there is no MCP server at this address (HTTP 404)"),
        ("key", "127.0.0.1 refuses us (HTTP 403). Check the key in its settings"),
        ("silent", "it did not answer within 2 s"),
        ("bad", "`ftp://a.example` must start with https:// or http://."),
    ] {
        assert_eq!(bench.failed(name).await.0, reason, "{name}");
        assert!(!format!("{:?}", bench.status(name)).contains("hunter2"));
    }
    assert!(!bench.failed("html").await.0.is_empty());
}

/// A server that wants a sign-in says so in its state, and in a call.
#[tokio::test]
async fn a_server_that_wants_a_sign_in_is_not_a_failure() {
    let closed = Arc::new(AtomicBool::new(false));
    let gate = closed.clone();
    let web = Web::new(move |request| {
        if gate.load(Ordering::SeqCst) || request.path == "/closed" {
            return Reply::Status(401, vec![("www-authenticate", "Bearer".into())], String::new());
        }
        plain(request)
    })
    .await;
    let bench = Bench::idle(|_| {});
    bench.settings.set(Scope::User, "closed", Some(json!({"type": "http", "url": web.url("/closed")})));
    bench.settings.set(Scope::User, "web", Some(json!({"type": "http", "url": web.url("/")})));
    bench.mcp.start();
    bench.state("closed", |status| status.state == ServerState::NeedsSignIn).await;
    bench.connected("web").await;
    closed.store(true, Ordering::SeqCst);
    let error = bench.err("mcp__web__echo", json!({"text": "a"})).await;
    assert!(error.contains("needs a sign-in") && error.contains("nothing was run"), "{error}");
}
