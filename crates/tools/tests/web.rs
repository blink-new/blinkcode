//! `WebFetch` and `WebSearch` against a real server on this machine.

#![allow(clippy::unwrap_used, reason = "a test may panic")]

mod support;

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use blinkcode_net::{Net, Settings};
use blinkcode_protocol::{Access, Secret, ToolContent};
use blinkcode_tools::BlinkSearch;
use serde_json::json;
use support::Bench;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

/// Answers each path with fixed bytes and notes what it was asked.
struct Site {
    origin: String,
    asked: Arc<Mutex<Vec<String>>>,
}

async fn site(pages: Vec<(&str, String)>) -> Site {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let asked: Arc<Mutex<Vec<String>>> = Arc::default();
    let pages: HashMap<String, String> =
        pages.into_iter().map(|(path, page)| (path.to_owned(), page.replace("ORIGIN", &origin))).collect();
    let (pages, notes) = (Arc::new(pages), Arc::clone(&asked));
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let (pages, notes) = (Arc::clone(&pages), Arc::clone(&notes));
            tokio::spawn(async move {
                let mut request = Vec::new();
                let mut buffer = [0; 4096];
                while !request.windows(4).any(|end| end == b"\r\n\r\n") {
                    match stream.read(&mut buffer).await {
                        Ok(count @ 1..) => request.extend_from_slice(&buffer[..count]),
                        _ => return,
                    }
                }
                let request = String::from_utf8_lossy(&request).into_owned();
                let path = request.split(' ').nth(1).unwrap_or_default().to_owned();
                notes.lock().unwrap().push(request);
                let missing = "HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\n\r\n".to_owned();
                let _ = stream.write_all(pages.get(&path).unwrap_or(&missing).as_bytes()).await;
            });
        }
    });
    Site { origin, asked }
}

fn answer(kind: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 200 OK\r\ncontent-type: {kind}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
    )
}

fn sends_to(target: &str) -> String {
    format!("HTTP/1.1 302 Found\r\nlocation: {target}\r\ncontent-length: 0\r\nconnection: close\r\n\r\n")
}

fn open_bench() -> Bench {
    Bench::with(|options| {
        options.local_pages = true;
        options.net = Net::new(Settings::default());
    })
}

/// CC-269, OC-068
#[tokio::test]
async fn a_page_is_read_once_and_kept() {
    let words = "Text of the page. ".repeat(40);
    let html =
        format!("<title>T</title><nav>Menu</nav><main><h1>Hi</h1><p>{words}<a href='/b'>b</a></p></main>");
    let site = site(vec![("/a", answer("text/html; charset=utf-8", &html))]).await;
    let bench = open_bench();
    let url = format!("{}/a#part", site.origin);
    let text = bench.ok("WebFetch", json!({"url": url, "prompt": "What is it?"})).await;
    assert!(text.starts_with(&format!("{}/a\nTitle: T\n\n# Hi\n\nText of", site.origin)), "{text}");
    assert!(text.contains(&format!("[b]({}/b)", site.origin)) && !text.contains("Menu"));
    assert_eq!(text, bench.ok("WebFetch", json!({"url": url})).await);
    assert_eq!(site.asked.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn a_long_text_comes_in_parts() {
    let lines: String = (0..20_000).map(|n| format!("line {n}\n")).collect();
    let site = site(vec![("/long.txt", answer("text/plain", &lines))]).await;
    let bench = open_bench();
    let url = format!("{}/long.txt", site.origin);
    let first = bench.ok("WebFetch", json!({"url": url})).await;
    let next: usize = first.rsplit("offset=").next().unwrap().trim_end_matches(']').parse().unwrap();
    assert!((30_000..=40_000).contains(&next));
    let second = bench.ok("WebFetch", json!({"url": url, "offset": next})).await;
    let last =
        first.lines().rev().find_map(|line| line.strip_prefix("line ")).unwrap().parse::<u32>().unwrap();
    assert!(second.contains(&format!("\n\nline {}\n", last + 1)), "{}", &second[..200]);
    assert!(bench.err("WebFetch", json!({"url": url, "offset": 99_999_999})).await.contains("has only"));
}

/// SAFE-161: a site may send around within itself; another site is another question.
#[tokio::test]
async fn redirects_stay_on_the_site() {
    let site = site(vec![
        ("/old", sends_to("/new")),
        ("/new", answer("text/plain", "here")),
        ("/away", sends_to("https://other.example/x")),
        ("/file", sends_to("file:///etc/passwd")),
        ("/round", sends_to("/round")),
    ])
    .await;
    let bench = open_bench();
    let origin = &site.origin;
    let get = |path: &str| json!({"url": format!("{origin}{path}")});
    assert_eq!(bench.ok("WebFetch", get("/old")).await, format!("{origin}/new (from {origin}/old)\n\nhere"));
    assert!(bench.err("WebFetch", get("/away")).await.contains("another site: https://other.example/x"));
    assert!(bench.err("WebFetch", get("/file")).await.contains("another site"));
    assert!(bench.err("WebFetch", get("/round")).await.contains("more than 10 times"));
    assert!(bench.err("WebFetch", get("/none")).await.contains("answered 404 Not Found"));
}

/// SAFE-156 to SAFE-160: by number, by name, and by a name that leads here.
#[tokio::test]
async fn private_addresses_are_never_opened() {
    let site = site(vec![("/", answer("text/plain", "secret"))]).await;
    let port = site.origin.rsplit(':').next().unwrap();
    let bench = Bench::with(|options| options.net = Net::new(Settings::default()));
    for host in [
        "127.0.0.1",
        "2130706433",
        "0x7f.1",
        "017700000001",
        "[::1]",
        "[::ffff:127.0.0.1]",
        "localhost",
        "app.localhost",
        "169.254.169.254",
        "10.0.0.1",
        "printer.local",
        "intranet",
    ] {
        let error = bench.err("WebFetch", json!({"url": format!("http://{host}:{port}/")})).await;
        assert!(error.contains("this computer or a private network"), "{host}: {error}");
    }
    assert!(site.asked.lock().unwrap().is_empty());
    // The person is asked about the address that is really meant.
    let open = open_bench();
    let access = open.access("WebFetch", json!({"url": "HTTP://2130706433/x"})).unwrap();
    assert_eq!(access, Access::Network { url: "http://127.0.0.1/x".into() });
    assert!(open.err("WebFetch", json!({"url": "file:///etc/passwd"})).await.contains("use Read"));
    assert!(open.err("WebFetch", json!({"url": "https://me:pw@example.com"})).await.contains("password"));
}

/// SAFE-158: the check that counts is the one when the connection is made.
#[tokio::test]
async fn a_name_that_leads_here_is_refused_when_connecting() {
    let site = site(vec![("/", answer("text/plain", "secret"))]).await;
    let net = Net::new(Settings::default());
    let url = site.origin.replace("127.0.0.1", "localhost");
    let error = net.public_client().await.unwrap().get(&url).send().await.unwrap_err();
    assert!(format!("{error:?}").contains("not on the open internet"), "{error:?}");
    assert!(site.asked.lock().unwrap().is_empty());
}

#[tokio::test]
async fn other_kinds_of_files_are_shown_or_named() {
    let site = site(vec![
        ("/data.json", answer("application/json", "{\"a\":1}")),
        ("/a.zip", answer("application/octet-stream", "PK\u{3}\u{4}\0\0")),
        ("/app", answer("text/html", "<html><body><div id=root></div></body></html>")),
        ("/broken.png", answer("image/png", "\u{89}")),
    ])
    .await;
    let bench = open_bench();
    let get = |path: &str| json!({"url": format!("{}{path}", site.origin)});
    assert!(bench.ok("WebFetch", get("/data.json")).await.ends_with("\n\n{\"a\":1}"));
    assert!(bench.err("WebFetch", get("/a.zip")).await.contains("a zip archive"));
    assert!(bench.ok("WebFetch", get("/app")).await.contains("may be made by JavaScript"));
    assert!(bench.call("WebFetch", get("/broken.png")).await.is_ok());
}

async fn signed_out(_: bool) -> Result<Secret, String> {
    Err("not signed in".into())
}

/// A key that lasts only for minutes may be dead by now. Another one is asked for once, and the same one again
/// helps nobody.
#[tokio::test]
async fn a_search_with_a_dead_key_goes_out_once_more_with_a_new_one() {
    for (new, asked_twice) in [("blnk_ak_new", true), ("blnk_ak_old", false)] {
        let refusal = "HTTP/1.1 401 X\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{}".to_owned();
        let site = site(vec![("/api/v1/search", refusal)]).await;
        let origin = site.origin.clone();
        let bench = Bench::with(|options| {
            let key = move |was_refused| async move {
                Ok(Secret::new(if was_refused { new } else { "blnk_ak_old" }))
            };
            options.search = vec![Arc::new(BlinkSearch::new(Net::new(Settings::default()), &origin, key))];
        });
        let error = bench.err("WebSearch", json!({"query": "x"})).await;
        assert!(error.contains("the key is not accepted"), "{error}");
        let asked = site.asked.lock().unwrap();
        let keys: Vec<_> = asked.iter().map(|one| one.contains("blnk_ak_new")).collect();
        assert_eq!(keys, if asked_twice { vec![false, true] } else { vec![false] });
    }
}

/// CC-271, OC-069
#[tokio::test]
async fn a_search_goes_through_blink() {
    let found = json!({"results": [
        {"title": "One", "url": "https://docs.example.com/a", "description": "First\n hit", "published": "2 days ago"},
        {"title": "Two", "url": "https://spam.example.net/", "description": "Second"},
    ]});
    let site = site(vec![("/api/v1/search", answer("application/json", &found.to_string()))]).await;
    let origin = site.origin.clone();
    let bench = Bench::with(|options| {
        let net = Net::new(Settings::default());
        // The first one is signed out, so the second one is asked.
        options.search = vec![
            Arc::new(BlinkSearch::new(net.clone(), "http://127.0.0.1:9", signed_out)),
            Arc::new(BlinkSearch::new(net, &origin, |_| async { Ok(Secret::new("blnk_ak_test")) })),
        ];
    });
    let text = bench.ok("WebSearch", json!({"q": "rust", "blocked_domains": "example.net"})).await;
    assert_eq!(text, "1. One (2 days ago)\nhttps://docs.example.com/a\nFirst hit");
    let asked = site.asked.lock().unwrap()[0].to_lowercase();
    assert!(
        asked.starts_with("post /api/v1/search") && asked.contains("authorization: bearer blnk_ak_test"),
        "{asked}"
    );
    let both = json!({"query": "x", "allowed_domains": ["a.com"], "blocked_domains": ["b.com"]});
    assert!(bench.err("WebSearch", both).await.contains("not both"));
}

#[tokio::test]
async fn a_search_that_fails_says_why() {
    let bench = Bench::with(|options| {
        options.search =
            vec![Arc::new(BlinkSearch::new(Net::new(Settings::default()), "http://127.0.0.1:9", signed_out))];
    });
    let error = bench.err("WebSearch", json!({"query": "x"})).await;
    assert!(error.contains("Blink: not signed in"), "{error}");
    assert!(Bench::new().tools.iter().all(|tool| tool.spec().name != "WebSearch"));
}

#[tokio::test]
async fn a_picture_from_the_web_is_shown() {
    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(2, 2).write_to(&mut png, image::ImageFormat::Png).unwrap();
    let png = png.into_inner();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/dot", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let _ = stream.read(&mut [0; 4096]).await;
        let head = format!("HTTP/1.1 200 OK\r\ncontent-length: {}\r\n\r\n", png.len());
        stream.write_all(&[head.as_bytes(), &png].concat()).await.unwrap();
    });
    let output = open_bench().call("WebFetch", json!({"url": url})).await.unwrap();
    assert!(matches!(&output.content[1], ToolContent::Image { media_type, .. } if media_type == "image/png"));
}
