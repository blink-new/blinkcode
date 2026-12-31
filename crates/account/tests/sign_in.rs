//! The whole sign-in, with a scripted service and a browser made of plain sockets.
#![allow(clippy::unwrap_used)]

use std::{collections::HashMap, time::Duration};

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use blinkcode_account::{
    Account, AccountError, Environment, Hosts, KeyLife, NextStep, PasteError, Place, Profiles, SignIn,
    SignInError, SignInKind,
};
use blinkcode_net::{Net, Settings};
use blinkcode_testkit::{FakeModel, Reply};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
};

const KEY: &str = "blnk_ak_1111111111111111one1";
const LIMITED: &str = "blnk_oa_3333333333333333oa33";
const LONG: Duration = Duration::from_secs(30);

fn account(server: &FakeModel) -> Account {
    let names = ["BLINK_APP_URL", "BLINK_APIS_URL", "BLINKCODE_CONSOLE_URL"];
    let environment: Environment = names.map(|name| (name, server.url())).into_iter().collect();
    Account::new(Net::new(Settings::default()), Hosts::from_environment(&environment).unwrap())
}

/// A service that knows the key, on a plan. The exchange is left to each test.
async fn service(plan: &str, exchange: Vec<Reply>) -> FakeModel {
    let server = FakeModel::start(exchange).await.unwrap();
    server.route(
        "/api/v1/ai/key",
        Reply::error(200, json!({"data": {"plan": plan, "is_free_tier": plan == "free"}})),
    );
    server
        .route("/api/v1/ai/credits", Reply::error(200, json!({"data": {"remaining": 5, "plan_credits": 1}})));
    let workspace = json!({"balance": {"workspace": {"id": "wsp_9", "name": "Pasted"}}});
    server.route("/api/usage/summary", Reply::error(200, workspace));
    server
}

fn new_key() -> Reply {
    Reply::error(
        200,
        json!({"key": KEY, "workspace_id": "wsp_1", "workspace_name": "Acme", "email": "a@example.com"}),
    )
}

fn query(sign_in: &SignIn) -> HashMap<String, String> {
    sign_in.address().query_pairs().into_owned().collect()
}

/// What the browser is told to open after Authorize.
fn back(sign_in: &SignIn, rest: &str) -> String {
    format!("/callback?{rest}&state={}", query(sign_in)["state"])
}

async fn browse(host: &str, port: u16, path: &str) -> String {
    let mut stream = TcpStream::connect((host, port)).await.unwrap();
    let request = format!("GET {path} HTTP/1.1\r\nHost: localhost:{port}\r\n\r\n");
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).await.unwrap();
    answer
}

/// Some systems need a moment to give a closed port back.
async fn port_closes(port: u16) {
    let closed = async {
        while TcpStream::connect(("127.0.0.1", port)).await.is_ok() {
            tokio::task::yield_now().await;
        }
    };
    tokio::time::timeout(blinkcode_testkit::HANGS, closed).await.expect("the port stays open");
}

fn exchanges(server: &FakeModel) -> Vec<Value> {
    server
        .requests()
        .into_iter()
        .filter(|request| request.method == "POST")
        .map(|request| request.body)
        .collect()
}

/// MODEL-274, MODEL-280
#[tokio::test]
async fn the_browser_brings_a_code_that_is_exchanged_once() {
    let server = service("pro", vec![new_key()]).await;
    let sign_in = account(&server).sign_in(SignInKind::Workspace, LONG).await.unwrap();
    let asked = query(&sign_in);
    assert_eq!(sign_in.address().path(), "/auth/cli");
    assert_eq!(asked["port"], sign_in.port().to_string());
    assert_eq!((asked["state"].len(), asked["code_challenge"].len()), (32, 43));

    let port = sign_in.port();
    let _idle = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    assert!(browse("127.0.0.1", port, "/favicon.ico").await.starts_with("HTTP/1.1 404"));
    let path = back(&sign_in, "code=c0de&workspace_id=wsp_evil");
    let page = browse("127.0.0.1", port, &path).await;
    assert!(page.starts_with("HTTP/1.1 200") && page.contains("You are signed in"), "{page}");
    assert!(!page.contains("c0de"));
    assert!(browse("127.0.0.1", port, &path).await.contains("You can close this page"));

    let done = sign_in.finish().await.unwrap();
    assert_eq!(done.key.expose(), KEY);
    assert_eq!(done.workspace_id.as_deref(), Some("wsp_1"), "from the service, not from the address");
    assert_eq!(done.profile(None).name, Profiles::DEFAULT);
    assert_eq!(done.standing.unwrap().next_step(account(&server).hosts()), None);
    let sent = exchanges(&server);
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["code"], "c0de");
    let verifier = sent[0]["code_verifier"].as_str().unwrap();
    assert_eq!(URL_SAFE_NO_PAD.encode(Sha256::digest(verifier)), asked["code_challenge"]);
    port_closes(port).await;
}

/// MODEL-274
#[tokio::test]
async fn a_browser_that_prefers_ipv6_works_too() {
    if tokio::net::TcpListener::bind("[::1]:0").await.is_err() {
        return; // This machine has no IPv6, so no browser on it uses it.
    }
    let server = service("pro", vec![new_key()]).await;
    let sign_in = account(&server).sign_in(SignInKind::Workspace, LONG).await.unwrap();
    assert!(browse("::1", sign_in.port(), &back(&sign_in, "code=c")).await.contains("You are signed in"));
    sign_in.finish().await.unwrap();
}

/// MODEL-279
#[tokio::test]
async fn a_foreign_page_changes_nothing() {
    let server = service("pro", vec![new_key()]).await;
    let sign_in = account(&server).sign_in(SignInKind::Workspace, LONG).await.unwrap();
    for _ in 0..200 {
        let answer = browse("127.0.0.1", sign_in.port(), "/callback?code=evil&state=wrong").await;
        assert!(answer.starts_with("HTTP/1.1 403"), "{answer}");
    }
    assert!(browse("127.0.0.1", sign_in.port(), "/callback?code=evil").await.starts_with("HTTP/1.1 403"));
    assert!(exchanges(&server).is_empty());
    browse("127.0.0.1", sign_in.port(), &back(&sign_in, "code=good")).await;
    sign_in.finish().await.unwrap();
    assert_eq!(exchanges(&server)[0]["code"], "good");
}

/// MODEL-278
#[tokio::test]
async fn nobody_finishing_cancelling_and_leaving_all_close_the_port() {
    let server = service("pro", vec![]).await;
    let account = account(&server);
    let late = account.sign_in(SignInKind::Workspace, Duration::from_millis(30)).await.unwrap();
    let port = late.port();
    assert!(matches!(late.finish().await, Err(SignInError::TimedOut)));
    port_closes(port).await;

    let left = account.sign_in(SignInKind::Workspace, LONG).await.unwrap();
    let port = left.port();
    drop(left);
    port_closes(port).await;

    let refused =
        account.sign_in(SignInKind::AiOnly { monthly_limit: None, life: None }, LONG).await.unwrap();
    browse("127.0.0.1", refused.port(), &back(&refused, "error=access_denied")).await;
    assert!(matches!(refused.finish().await, Err(SignInError::Cancelled)));
    assert!(server.requests().is_empty());
}

/// MODEL-281
#[tokio::test]
async fn a_failed_exchange_is_not_repeated() {
    for reply in [
        Reply::error(400, json!({"error": "Invalid or expired code"})),
        Reply::error(403, Value::Null),
        Reply::error(429, json!({"error": {"message": "slow down", "code": "rate_limited"}})),
        Reply::error(500, json!({"error": "x"})),
        Reply::text("x").cut_after(0),
    ] {
        let server = service("pro", vec![reply, new_key()]).await;
        let sign_in = account(&server).sign_in(SignInKind::Workspace, LONG).await.unwrap();
        let page = browse("127.0.0.1", sign_in.port(), &back(&sign_in, "code=c")).await;
        assert!(page.contains("That did not work"), "{page}");
        let error = sign_in.finish().await.unwrap_err();
        assert!(matches!(error, SignInError::Exchange(_)), "{error:?}");
        assert!(
            error.to_string().starts_with("The sign-in could not be finished. Start it again. "),
            "{error}"
        );
        assert_eq!(exchanges(&server).len(), 1);
    }
}

/// MODEL-275, MODEL-276, TUI-198
#[tokio::test]
async fn over_ssh_the_last_address_is_pasted() {
    let server = service("pro", vec![new_key()]).await;
    let sign_in = account(&server).sign_in(SignInKind::Workspace, LONG).await.unwrap();
    let paste = sign_in.paste();
    let port = sign_in.port();
    assert_eq!(sign_in.tunnel_command("me@box"), format!("ssh -L {port}:localhost:{port} me@box"));
    assert!(matches!(paste.submit(sign_in.address().as_str()).await, Err(PasteError::AddressToOpen)));
    let other = format!("http://localhost:{port}/callback?code=c&state=other");
    assert!(matches!(paste.submit(&other).await, Err(PasteError::OtherSignIn)));
    assert!(matches!(paste.submit("hello").await, Err(PasteError::Key(_))));

    let whole = format!("http://localhost:{port}{}", back(&sign_in, "code=c0de"));
    let (first, second) = whole.split_at(40);
    paste.submit(&format!("\u{1b}[200~ {first}\n  {second}\r\n\u{1b}[201~")).await.unwrap();
    assert!(matches!(paste.submit(&whole).await, Err(PasteError::AlreadyUsed)));
    assert_eq!(sign_in.finish().await.unwrap().workspace_name.as_deref(), Some("Acme"));
    assert_eq!(exchanges(&server)[0]["code"], "c0de");
}

/// MODEL-283
#[tokio::test]
async fn a_pasted_key_is_checked_and_a_bad_one_leaves_the_field_open() {
    let server = FakeModel::start([]).await.unwrap();
    let bad = Reply::error(401, json!({"error": {"message": "Unknown key", "code": "invalid_api_key"}}));
    for path in ["/api/v1/ai/key", "/api/v1/ai/credits", "/api/usage/summary"] {
        server.route(path, bad.clone());
    }
    let sign_in = account(&server).sign_in(SignInKind::Workspace, LONG).await.unwrap();
    let error = sign_in.paste().submit(KEY).await.unwrap_err();
    assert!(
        matches!(&error, PasteError::Refused(AccountError::Refused(r)) if r.message == "Unknown key"),
        "{error:?}"
    );

    let good = service("free", vec![]).await;
    let sign_in = account(&good).sign_in(SignInKind::Workspace, LONG).await.unwrap();
    sign_in.paste().submit(&format!(" {KEY}\n")).await.unwrap();
    let done = sign_in.finish().await.unwrap();
    assert_eq!(done.workspace_name.as_deref(), Some("Pasted"));
    let step = done.standing.unwrap().next_step(account(&good).hosts());
    assert!(matches!(step, Some(NextStep::ChoosePlan { .. })), "said right after the sign-in");
}

#[tokio::test]
async fn the_ai_only_sign_in_has_its_own_page_and_never_becomes_the_shared_one() {
    let server = service("pro", vec![Reply::error(200, json!({"key": LIMITED, "user_id": "user_1"}))]).await;
    let kind = SignInKind::AiOnly { monthly_limit: Some(10), life: Some(KeyLife::Month) };
    let sign_in = account(&server).sign_in(kind, LONG).await.unwrap();
    let asked = query(&sign_in);
    assert_eq!(sign_in.address().path(), "/auth");
    assert_eq!(asked["callback_url"], format!("http://localhost:{}/callback", sign_in.port()));
    let fixed =
        ["code_challenge_method", "key_label", "limit", "expiration"].map(|name| asked[name].as_str());
    assert_eq!(fixed, ["S256", "Blink Code", "10", "30-days"]);
    browse("127.0.0.1", sign_in.port(), &back(&sign_in, "code=c")).await;
    let done = sign_in.finish().await.unwrap();
    assert_eq!(done.profile(None).name, Profiles::AI_ONLY);
    let exchange = server.requests().into_iter().find(|request| request.method == "POST").unwrap();
    assert_eq!(exchange.path, "/api/v1/ai/auth/keys");
    assert_eq!(exchange.body["code_challenge_method"], "S256");
}

/// A key that arrived is never lost because the plan could not be asked.
#[tokio::test]
async fn a_new_key_survives_a_service_that_is_down_right_after() {
    let server = FakeModel::start([new_key()]).await.unwrap();
    let sign_in = account(&server).sign_in(SignInKind::Workspace, LONG).await.unwrap();
    browse("127.0.0.1", sign_in.port(), &back(&sign_in, "code=c")).await;
    let done = sign_in.finish().await.unwrap();
    assert_eq!(done.key.expose(), KEY);
    assert!(done.standing.is_err());
}

/// MODEL-275
#[test]
fn a_remote_shell_is_noticed() {
    let place = |pairs: &[(&str, &str)]| Place::detect(&pairs.iter().copied().collect());
    assert_eq!(place(&[("SSH_CONNECTION", "10.0.0.1 1 10.0.0.2 22"), ("DISPLAY", ":0")]), Place::Elsewhere);
    assert!(Place::Elsewhere.patience() > Place::Here.patience());
}
