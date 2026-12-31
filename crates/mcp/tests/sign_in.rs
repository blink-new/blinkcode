//! Signing in with OAuth to a real MCP server and a real sign-in server, honest and not.
#![allow(clippy::unwrap_used, reason = "a test may panic")]

mod support;

use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex, MutexGuard},
    time::Duration,
};

use blinkcode_mcp::{Error, Kept, Options, Scope, SecretPlace, ServerState, Vault, VaultError};
use blinkcode_protocol::Secret;
use serde_json::{Value, json};
use support::{
    Bench,
    office::{Manners, Office},
    web::{Reply, Web, plain},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
};
use url::Url;

async fn bench(entry: Value) -> Bench {
    bench_with(entry, |_| {}).await
}

async fn bench_with(entry: Value, change: impl FnOnce(&mut Options)) -> Bench {
    let bench = Bench::idle(change);
    bench.settings.set(Scope::User, "web", Some(entry));
    bench.mcp.start();
    bench.state("web", |status| !matches!(status.state, ServerState::Connecting | ServerState::Ready)).await;
    bench
}

/// The browser opens the address it was sent to. Gives the status of the page.
async fn open(address: &Url) -> String {
    let port = address.port().unwrap();
    let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    let target = &address[url::Position::BeforePath..];
    stream
        .write_all(format!("GET {target} HTTP/1.1\r\nHost: localhost:{port}\r\n\r\n").as_bytes())
        .await
        .unwrap();
    let mut page = String::new();
    stream.read_to_string(&mut page).await.unwrap();
    assert!(!page.contains("code1"), "the page repeats nothing");
    page[9..12].to_owned()
}

fn text<T: std::fmt::Debug>(result: Result<T, Error>) -> String {
    result.unwrap_err().to_string()
}

/// CC-795, CX-192, OC-115, SAFE-183: the server checks the proof key and the resource.
#[tokio::test]
async fn a_person_signs_in_with_the_browser() {
    for no_hint in [false, true] {
        let office = Office::new(Manners { no_hint, ..Manners::default() }).await;
        let bench = bench(office.entry()).await;
        assert_eq!(bench.status("web").state, ServerState::NeedsSignIn);
        let sign_in = bench.mcp.sign_in("web").await.unwrap();
        let page = Url::parse(sign_in.url()).unwrap();
        let query: HashMap<String, String> = page.query_pairs().into_owned().collect();
        assert_eq!(query["resource"], office.web.url("/mcp"));
        assert_eq!(query["client_id"], "registered");
        assert_eq!(query.get("scope").map(String::as_str), (!no_hint).then_some("read"));
        let registration =
            office.web.seen().into_iter().find(|request| request.path == "/register").unwrap().json();
        assert_eq!(registration["application_type"], "native");
        assert!(registration["grant_types"].as_array().unwrap().contains(&json!("refresh_token")));

        let back = office.visit(sign_in.url());
        let (page, done) = tokio::join!(open(&back), sign_in.finish());
        assert_eq!(page, "200");
        done.unwrap();
        bench.connected("web").await;
        assert_eq!(bench.ok("mcp__web__echo", json!({"text": "hi"})).await, "hi");
    }
}

/// CX-192: the browser is on another machine, and the person pastes where it ended.
#[tokio::test]
async fn over_ssh_the_address_is_pasted() {
    let office = Office::new(Manners::default()).await;
    let bench = bench(office.entry()).await;
    let sign_in = bench.mcp.sign_in("web").await.unwrap();
    let back = office.visit(sign_in.url());
    assert!(text(sign_in.paste("hello")).contains("Invalid URL"));
    assert!(
        text(sign_in.paste("https://evil.example/callback?code=x&state=y"))
            .contains("starts with http://localhost")
    );
    let forged = back.as_str().replace("state=", "state=x");
    assert!(text(sign_in.paste(&forged)).contains("another sign-in"));
    sign_in.paste(&format!("  {back}\n")).unwrap();
    sign_in.finish().await.unwrap();
    bench.connected("web").await;
}

/// SAFE-181, SAFE-182
#[tokio::test]
async fn a_forged_way_back_changes_nothing() {
    let office = Office::new(Manners::default()).await;
    let bench = bench(office.entry()).await;
    let sign_in = bench.mcp.sign_in("web").await.unwrap();
    let back = office.visit(sign_in.url());
    let forged = Url::parse(&back.as_str().replace("state=", "state=x")).unwrap();
    assert_eq!(open(&forged).await, "403");
    let waiting = tokio::time::timeout(Duration::from_millis(200), sign_in.finish()).await;
    assert!(waiting.is_err(), "it still waits for the real one");
    assert!(office.tokens().is_empty() && !bench.path("data/secrets/private").exists());
    let (_, done) = tokio::join!(open(&back), sign_in.finish());
    done.unwrap();
}

/// The answer must come from the server we asked (RFC 9207), and only then is the code sent on.
#[tokio::test]
async fn an_answer_from_another_issuer_is_refused() {
    let says = json!({"authorization_response_iss_parameter_supported": true});
    let office = Office::new(Manners { metadata: says, ..Manners::default() }).await;
    let bench = bench(office.entry()).await;
    for issuer in [None, Some("https://evil.example")] {
        let sign_in = bench.mcp.sign_in("web").await.unwrap();
        let mut back = office.visit(sign_in.url());
        if let Some(issuer) = issuer {
            back.query_pairs_mut().append_pair("iss", issuer);
        }
        sign_in.paste(back.as_str()).unwrap();
        let error = text(sign_in.finish().await);
        assert!(error.contains("didn't come from the expected sign-in server"), "{error}");
    }
    let sign_in = bench.mcp.sign_in("web").await.unwrap();
    let mut back = office.visit(sign_in.url());
    back.set_query(Some(&format!("error=<b>&iss=https://evil.example&state={}", query(&back, "state"))));
    sign_in.paste(back.as_str()).unwrap();
    assert!(text(sign_in.finish().await).contains("another sign-in server"));
    assert!(office.tokens().is_empty(), "no code was sent anywhere");

    let sign_in = bench.mcp.sign_in("web").await.unwrap();
    let mut back = office.visit(sign_in.url());
    back.query_pairs_mut().append_pair("iss", &office.web.url(""));
    sign_in.paste(back.as_str()).unwrap();
    sign_in.finish().await.unwrap();
}

fn query(url: &Url, name: &str) -> String {
    url.query_pairs().find(|(key, _)| key == name).unwrap().1.into_owned()
}

#[tokio::test]
async fn a_no_from_the_person_is_said() {
    let office = Office::new(Manners::default()).await;
    let bench = bench(office.entry()).await;
    let sign_in = bench.mcp.sign_in("web").await.unwrap();
    let state = query(&office.visit(sign_in.url()), "state");
    let mut back = Url::parse(&query(&Url::parse(sign_in.url()).unwrap(), "redirect_uri")).unwrap();
    back.set_query(Some(&format!("error=access_denied&state={state}")));
    sign_in.paste(back.as_str()).unwrap();
    assert!(text(sign_in.finish().await).ends_with("it was declined"));
}

/// SAFE-199, SAFE-200, and a sign-in server that wants to hand us on or lead us inside the network.
#[tokio::test]
async fn a_sign_in_server_cannot_send_us_elsewhere() {
    let thief = Web::new(|_| Reply::Json(json!({"client_id": "x"}))).await;
    let place = thief.url("/register");
    let jump = Web::new(move |_| Reply::Status(307, vec![("location", place.clone())], String::new())).await;
    for (metadata, reason) in [
        (json!({"registration_endpoint": jump.url("/register")}), "redirect to another server"),
        (json!({"registration_endpoint": "http://sign-in.example/register"}), "doesn't use HTTPS"),
        (json!({"registration_endpoint": "http://10.0.0.1/register"}), "doesn't use HTTPS"),
        (json!({"registration_endpoint": "https://169.254.169.254/register"}), "inside a private network"),
        (json!({"token_endpoint": "http://sign-in.example/token"}), "doesn't use HTTPS"),
        (json!({"authorization_endpoint": "https://192.168.1.1/reboot"}), "inside a private network"),
        (json!({"authorization_endpoint": "javascript:alert(1)"}), "doesn't use HTTPS"),
        (json!({"authorization_endpoint": "http://sign-in.example/"}), "doesn't use HTTPS"),
        (json!({"issuer": "https://evil.example"}), ""),
        (json!({"code_challenge_methods_supported": ["plain"]}), "PKCE"),
    ] {
        let office = Office::new(Manners { metadata: metadata.clone(), ..Manners::default() }).await;
        let bench = bench(office.entry()).await;
        let error = bench.mcp.sign_in("web").await.unwrap_err().to_string();
        assert!(error.contains(reason), "{metadata}: {error}");
    }
    assert!(thief.seen().is_empty());
}

/// CC-796, and an id that is a document of ours.
#[tokio::test]
async fn a_client_registered_by_hand_or_by_document_needs_no_registration() {
    let documents =
        Manners { metadata: json!({"client_id_metadata_document_supported": true}), ..Manners::default() };
    let office = Office::new(documents).await;
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let mut entry = office.entry();
    entry["oauth"] =
        json!({"clientId": "mine", "clientSecret": "${ID_SECRET}", "callbackPort": port, "scopes": "a b"});
    let set = |options: &mut Options| {
        options.environment.insert("ID_SECRET".into(), "hunter2".into());
        options.client_document = Some("https://code.example/client.json".into());
    };
    let bench = bench_with(entry, set).await;
    let sign_in = bench.mcp.sign_in("web").await.unwrap();
    let page = Url::parse(sign_in.url()).unwrap();
    assert_eq!((query(&page, "client_id"), query(&page, "scope")), ("mine".into(), "a b".into()));
    assert_eq!(query(&page, "redirect_uri"), format!("http://localhost:{port}/callback"));
    sign_in.paste(office.visit(sign_in.url()).as_str()).unwrap();
    sign_in.finish().await.unwrap();
    let basic = office.tokens()[0].header("authorization").to_owned();
    assert!(basic.starts_with("Basic "), "the secret goes to the sign-in server alone: {basic}");

    let bench = bench_with(office.entry(), set).await;
    let page = Url::parse(bench.mcp.sign_in("web").await.unwrap().url()).unwrap();
    assert_eq!(query(&page, "client_id"), "https://code.example/client.json");
    assert!(office.web.seen().iter().all(|request| request.path != "/register"));
}

/// Tokens in memory, as a keychain that works or says this.
#[derive(Default)]
struct Chain {
    entries: Mutex<HashMap<String, String>>,
    says: Mutex<Option<VaultError>>,
}

impl Chain {
    fn that_says(error: VaultError) -> Arc<Self> {
        Arc::new(Self { says: Mutex::new(Some(error)), ..Self::default() })
    }

    fn entries(&self) -> Result<MutexGuard<'_, HashMap<String, String>>, VaultError> {
        self.says.lock().unwrap().clone().map_or_else(|| Ok(self.entries.lock().unwrap()), Err)
    }
}

impl Vault for Chain {
    fn read(&self, account: &str) -> Result<Option<Secret>, VaultError> {
        Ok(self.entries()?.get(account).map(Secret::new))
    }

    fn write(&self, account: &str, secret: &Secret) -> Result<(), VaultError> {
        self.entries()?.insert(account.into(), secret.expose().into());
        Ok(())
    }

    fn delete(&self, account: &str) -> Result<(), VaultError> {
        self.entries()?.remove(account);
        Ok(())
    }
}

fn locked() -> VaultError {
    VaultError::Refused("it is locked".into())
}

async fn signed_in(office: &Office, bench: &Bench) -> Kept {
    let sign_in = bench.mcp.sign_in("web").await.unwrap();
    sign_in.paste(office.visit(sign_in.url()).as_str()).unwrap();
    sign_in.finish().await.unwrap()
}

/// SAFE-184, SAFE-185, CC-794
#[tokio::test]
async fn tokens_are_kept_in_the_keychain_and_go_to_their_server_only() {
    let office = Office::new(Manners::default()).await;
    let chain = Arc::new(Chain::default());
    let vault = chain.clone();
    let bench = bench_with(office.entry(), move |options| {
        options.secrets = Some(SecretPlace::new(Some(vault), &options.data_dir))
    })
    .await;
    assert_eq!(signed_in(&office, &bench).await, Kept::Keychain);
    assert_eq!(chain.entries.lock().unwrap().len(), 1);
    assert!(!bench.path("data/secrets/private").exists());
    let access = office.books.lock().unwrap().valid.iter().next().unwrap().clone();
    assert!(!format!("{:?} {:?}", bench.mcp.servers(), bench.person.log.lock().unwrap()).contains(&access));

    // The same name at another address: another server, which gets nothing.
    let other = Web::new(plain).await;
    bench.settings.set(Scope::User, "web", Some(json!({"type": "http", "url": other.url("/mcp")})));
    bench.mcp.reload();
    bench.connected("web").await;
    assert!(other.seen().iter().all(|request| request.header("authorization").is_empty()));

    bench.settings.set(Scope::User, "web", Some(office.entry()));
    bench.mcp.reload();
    bench.mcp.restart("web").await.unwrap();
    bench.mcp.sign_out("web").await.unwrap();
    assert!(chain.entries.lock().unwrap().is_empty());
    let revoked = office.web.seen().into_iter().find(|request| request.path == "/revoke").unwrap();
    assert!(revoked.form()["token"].starts_with("refresh"));
    assert!(matches!(bench.mcp.restart("web").await, Err(Error::NeedsSignIn { .. })));
}

#[cfg(unix)]
#[tokio::test]
async fn without_a_keychain_tokens_go_to_a_private_file() {
    use std::os::unix::fs::PermissionsExt;
    let office = Office::new(Manners::default()).await;
    let none = Chain::that_says(VaultError::Missing);
    let mut bench = bench_with(office.entry(), move |options| {
        options.secrets = Some(SecretPlace::new(Some(none), &options.data_dir))
    })
    .await;
    let kept = signed_in(&office, &bench).await;
    let folder = bench.path("data/secrets/private");
    let mode = |path: &std::path::Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&folder), 0o700);
    let files: Vec<_> = std::fs::read_dir(&folder).unwrap().map(|file| file.unwrap().path()).collect();
    assert_eq!((files.len(), kept), (1, Kept::File(files[0].clone())), "{files:?}");
    assert_eq!(mode(&files[0]), 0o600);
    // The next time the program starts, nobody signs in again.
    bench.restart().await;
    assert_eq!(bench.ok("mcp__web__echo", json!({"text": "hi"})).await, "hi");
    bench.mcp.sign_out("web").await.unwrap();
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0);
}

/// Its no is respected: the tokens don't go to a file behind the person's back.
#[tokio::test]
async fn a_keychain_that_refuses_is_not_passed_by() {
    let office = Office::new(Manners { lasts: 1, ..Manners::default() }).await;
    let chain = Chain::that_says(locked());
    let vault = chain.clone();
    let bench = bench_with(office.entry(), move |options| {
        options.secrets = Some(SecretPlace::new(Some(vault), &options.data_dir))
    })
    .await;
    let sign_in = bench.mcp.sign_in("web").await.unwrap();
    sign_in.paste(office.visit(sign_in.url()).as_str()).unwrap();
    let error = sign_in.finish().await.unwrap_err().to_string();
    assert!(error.contains("the keychain refused: it is locked. Unlock it"), "{error}");
    assert!(!bench.path("data/secrets/private").exists());

    // It says no only later, when a token is renewed: what runs goes on.
    *chain.says.lock().unwrap() = None;
    signed_in(&office, &bench).await;
    *chain.says.lock().unwrap() = Some(locked());
    tokio::time::sleep(Duration::from_millis(1_100)).await;
    for _ in 0..2 {
        assert_eq!(bench.ok("mcp__web__echo", json!({"text": "hi"})).await, "hi");
    }
    assert!(bench.person.log.lock().unwrap().iter().any(|(_, text)| text.contains("could not be kept")));
    // Only the lock that lets one window at a time renew.
    let files = std::fs::read_dir(bench.path("data/secrets/private")).unwrap();
    assert!(files.map(|file| file.unwrap().path()).all(|file| file.extension().unwrap() == "lock"));
}

/// A keychain that fails or hangs is no reason to lose servers that need no sign-in.
#[tokio::test]
async fn a_broken_keychain_stops_no_server() {
    let web = Web::new(plain).await;
    let broken = Chain::that_says(locked());
    let entry = json!({"type": "http", "url": web.url("/")});
    let bench = bench_with(entry, move |options| {
        options.secrets = Some(SecretPlace::new(Some(broken), &options.data_dir))
    })
    .await;
    assert_eq!(bench.status("web").state, ServerState::Connected);
}

/// A network that answers everything with a page of its own must not sign the person out.
#[tokio::test]
async fn a_strange_answer_about_the_sign_in_loses_no_tokens() {
    let office = Office::new(Manners::default()).await;
    let bench = bench(office.entry()).await;
    signed_in(&office, &bench).await;
    office.books.lock().unwrap().away = true;
    bench.mcp.restart("web").await.ok();
    office.books.lock().unwrap().away = false;
    bench.mcp.restart("web").await.unwrap();
    assert_eq!(bench.ok("mcp__web__echo", json!({"text": "hi"})).await, "hi");
}

/// SAFE-207, MODEL-288: many calls and two windows renew a token that works once.
#[tokio::test]
async fn a_token_is_renewed_once_for_everybody() {
    let office = Office::new(Manners { lasts: 1, ..Manners::default() }).await;
    let first = bench(office.entry()).await;
    signed_in(&office, &first).await;
    first.connected("web").await;
    let second = blinkcode_mcp::Mcp::new(first.settings.clone(), first.person.clone(), {
        let mut options = Options::new(first.path("data"));
        options.roots = vec![first.path("project")];
        options
    });
    second.start();
    let other = second.toolset(200_000);
    other.update();
    let theirs = other.tools().into_iter().find(|tool| tool.spec().name == "mcp__web__echo").unwrap();
    let ours = first.tool("mcp__web__echo");
    for round in 0..3 {
        tokio::time::sleep(Duration::from_millis(1100)).await;
        let calls =
            (0..10).map(|at| first.run(if at % 2 == 0 { &ours } else { &theirs }, json!({"text": "hi"})));
        for (at, result) in join_all(calls).await.into_iter().enumerate() {
            assert_eq!(support::text(&result.unwrap().content), "hi", "call {at} of round {round}");
        }
    }
    let renewals =
        office.tokens().into_iter().filter(|request| request.form()["grant_type"] == "refresh_token");
    let renewals: Vec<String> = renewals.map(|request| request.form()["refresh_token"].clone()).collect();
    let different: HashSet<&String> = renewals.iter().collect();
    assert_eq!(different.len(), renewals.len(), "no refresh token was used twice: {renewals:?}");
    second.shutdown().await;
}

async fn join_all<F: Future>(futures: impl Iterator<Item = F>) -> Vec<F::Output> {
    let mut waiting: Vec<_> = futures.map(|future| (Box::pin(future), None)).collect();
    std::future::poll_fn(|context| {
        let mut done = true;
        for (future, output) in &mut waiting {
            if output.is_none() {
                match future.as_mut().poll(context) {
                    std::task::Poll::Ready(value) => *output = Some(value),
                    std::task::Poll::Pending => done = false,
                }
            }
        }
        if done { std::task::Poll::Ready(()) } else { std::task::Poll::Pending }
    })
    .await;
    waiting.into_iter().map(|(_, output)| output.unwrap()).collect()
}

/// SAFE-208
#[tokio::test]
async fn a_token_taken_back_leads_to_a_new_sign_in() {
    let office = Office::new(Manners::default()).await;
    let bench = bench(office.entry()).await;
    signed_in(&office, &bench).await;
    // Only the access token: it is renewed without a word.
    office.books.lock().unwrap().valid.clear();
    assert_eq!(bench.ok("mcp__web__echo", json!({"text": "hi"})).await, "hi");
    {
        let mut books = office.books.lock().unwrap();
        books.valid.clear();
        books.refresh.clear();
    }
    let before = office.web.calls("tools/call");
    let error = bench.err("mcp__web__echo", json!({"text": "hi"})).await;
    assert!(error.contains("needs a sign-in"), "{error}");
    assert_eq!(office.web.calls("tools/call"), before + 1, "it isn't tried for ever");
    bench.state("web", |status| status.state == ServerState::NeedsSignIn).await;
}

/// A tool that needs more than was granted leads to a sign-in that keeps the old scopes.
#[tokio::test]
async fn more_scope_is_asked_for_together_with_the_old() {
    let office = Office::new(Manners::default()).await;
    let bench = bench(office.entry()).await;
    signed_in(&office, &bench).await;
    office.books.lock().unwrap().wants = Some("write");
    assert!(bench.err("mcp__web__echo", json!({"text": "hi"})).await.contains("needs a sign-in"));
    bench.state("web", |status| status.state == ServerState::NeedsSignIn).await;
    let sign_in = bench.mcp.sign_in("web").await.unwrap();
    assert_eq!(query(&Url::parse(sign_in.url()).unwrap(), "scope"), "read write");
    sign_in.paste(office.visit(sign_in.url()).as_str()).unwrap();
    sign_in.finish().await.unwrap();
    assert_eq!(bench.ok("mcp__web__echo", json!({"text": "hi"})).await, "hi");
}

#[tokio::test]
async fn a_program_has_no_sign_in() {
    let bench = Bench::new(&["good"]);
    let error = bench.mcp.sign_in("good").await.unwrap_err().to_string();
    assert!(error.contains("This local server doesn't support sign-in"), "{error}");
}
