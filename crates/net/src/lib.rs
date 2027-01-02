//! The one HTTP client of Blink Code.
//!
//! Model calls, sign-in, MCP, web fetches and updates all go through a [`Net`], so a proxy or
//! a company certificate is set once and holds everywhere.
//!
//! ```no_run
//! # async fn example() -> Result<(), blinkcode_net::NetError> {
//! let net = blinkcode_net::Net::new(blinkcode_net::Settings::from_env());
//! let url = "https://example.com/v1/models";
//! let answer = net.client(url).await?.get(url).send().await.map_err(|e| net.explain(url, &e))?;
//! # Ok(()) }
//! ```

#![cfg_attr(not(test), deny(clippy::disallowed_methods))]

mod body;
mod failure;
mod line;
#[cfg(target_os = "linux")]
mod mozilla;
mod public;
mod settings;

use std::{
    fs,
    future::poll_fn,
    path::Path,
    pin::Pin,
    sync::{Arc, atomic::Ordering},
    time::{Duration, Instant, SystemTime},
};

use body::Sending;
pub use body::Sent;
pub use failure::{FailureKind, NetError};
use http_body::Body as _;
use line::{Counts, Line};
pub use public::is_public;
pub use reqwest;
use reqwest::{
    Body, Certificate, Client, ClientBuilder, Identity, NoProxy, Proxy, Request, Response, redirect,
};
use rustls::{
    RootCertStore,
    pki_types::{CertificateDer, pem::PemObject},
};
pub use settings::Settings;
use tokio::sync::Mutex;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
/// A connection unused for this long may be dead without us knowing, so a new one is made.
const POOL_IDLE: Duration = Duration::from_secs(55);
/// Shorter would be worse: when a line stands still for some seconds, what was sent still arrives,
/// and whoever gave up asks, and pays, again.
const PING_EVERY: Duration = Duration::from_secs(10);
/// A good line opens a connection in less, and where the first packet was lost the system waits a
/// whole second before it sends it again.
const SECOND_AFTER: Duration = Duration::from_millis(600);
/// No piece of a request left for this long, though its connection is open. A slow upload that goes on
/// needs about half a second for a piece.
const STUCK_AFTER: Duration = Duration::from_secs(2);
/// How often a request goes out again that the server says it never looked at.
const MOST_REFUSALS: usize = 2;

/// Cheap to clone; clones share their connections.
#[derive(Clone)]
pub struct Net(Arc<Inner>);

struct Inner {
    settings: Settings,
    routed: Held,
    /// For this machine itself, which a proxy can't reach.
    direct: Held,
    /// For pages a model picked: never this machine or the network around it.
    public: Held,
    /// For [`Net::send`], which puts another in its place when that one is quicker.
    raced: Held,
    counts: Arc<Counts>,
}

type Held = Mutex<Option<Ready>>;

/// A client with its open connections.
struct Ready {
    client: Client,
    line: Line,
    /// When it was last asked for, by both clocks.
    used: (Instant, SystemTime),
    /// The files it was made from. A company renews its certificates every few weeks or hours.
    files: Vec<Option<SystemTime>>,
}

#[derive(Clone, Copy)]
enum Route {
    Proxied,
    Direct,
    Public,
    Raced,
}

impl Net {
    /// Does no work: certificates are read when the first request needs them.
    pub fn new(settings: Settings) -> Self {
        Self(Arc::new(Inner {
            settings,
            routed: Held::default(),
            direct: Held::default(),
            public: Held::default(),
            raced: Held::default(),
            counts: Arc::default(),
        }))
    }

    /// Read certificates in the background, so the first request doesn't wait for them.
    /// Needs a running Tokio runtime. A problem shows up at the first request.
    pub fn warm_up(&self) {
        let net = self.clone();
        tokio::spawn(async move { net.get(Route::Raced).await.map(drop).ok() });
    }

    /// The client for this address. It never follows a redirect: a key must not travel to a
    /// host nobody chose. See [`Net::redirected`].
    pub async fn client(&self, url: &str) -> Result<Client, NetError> {
        let parsed = reqwest::Url::parse(url).map_err(|_| {
            NetError::settings(format!("`{}` isn't a valid web address", failure::shown(url)))
        })?;
        if !matches!(parsed.scheme(), "http" | "https") {
            return Err(NetError::settings(format!(
                "`{}` must start with https:// or http://",
                failure::shown(url)
            )));
        }
        self.get(if is_this_machine(&parsed) { Route::Direct } else { Route::Proxied }).await
    }

    /// The client for addresses nobody vouches for. It connects to the open internet only,
    /// checked when it connects. Follows no redirect either.
    ///
    /// An address written as a number is not looked up: check it with [`is_public`]. Behind a
    /// proxy it is the proxy that looks names up.
    pub async fn public_client(&self) -> Result<Client, NetError> {
        self.get(Route::Public).await
    }

    /// Leaves every open connection to those who use it now, and opens new ones from here on.
    /// For after a connection that broke or went silent: with HTTP/2 the next request would
    /// go over the same one, which may lead to a network that is gone.
    pub async fn renew(&self) {
        for held in [&self.0.routed, &self.0.direct, &self.0.public, &self.0.raced] {
            *held.lock().await = None;
        }
    }

    /// Sends a request and gives the answer when it begins. When its connection isn't ready soon, or
    /// stands still before all of it was sent, a second one is opened beside it, and the one that is
    /// quicker carries the request. The server gets it whole once in any case, see [`Sending`].
    pub async fn send(&self, mut request: Request) -> Result<Response, NetError> {
        let url = request.url().to_string();
        let explain = |error: reqwest::Error| self.explain(&url, &error);
        let route = if is_this_machine(request.url()) { Route::Direct } else { Route::Raced };
        // One that is read from somewhere can't be sent on a second way.
        if request.body().is_some_and(|body| body.as_bytes().is_none()) {
            return self.get(route).await?.execute(request).await.map_err(explain);
        }
        let whole = match request.body_mut().take() {
            Some(mut body) => poll_fn(|context| Pin::new(&mut body).poll_frame(context)).await,
            None => None,
        };
        let whole = whole.and_then(|frame| frame.ok()?.into_data().ok()).unwrap_or_default();
        let mut refusals = 0;
        loop {
            let sending = Sending::new(whole.clone());
            match self.race(route, &request, &sending).await? {
                Err(error) if refusals < MOST_REFUSALS && failure::was_never_looked_at(&error) => {
                    refusals += 1
                }
                Ok(mut answer) => {
                    answer.extensions_mut().insert(sending.sent());
                    return Ok(answer);
                }
                Err(error) => return Err(explain(error)),
            }
        }
    }

    async fn race(
        &self,
        route: Route,
        request: &Request,
        sending: &Sending,
    ) -> Result<reqwest::Result<Response>, NetError> {
        let is_empty = sending.is_empty();
        let carried_by = |number| {
            let mut copy = request.try_clone()?;
            if !is_empty {
                *copy.body_mut() = Some(Body::wrap(sending.for_carrier(number)));
            }
            Some(copy)
        };
        let not_copied = || NetError::settings("Couldn't prepare the request");
        let (client, line) = self.ready(route).await?;
        let first = client.execute(carried_by(1).ok_or_else(not_copied)?);
        if matches!(route, Route::Direct) {
            return Ok(first.await);
        }
        tokio::pin!(first);
        let mut progress = sending.progress();
        loop {
            let has_begun = progress.borrow_and_update().pieces > 0;
            let is_opening = !has_begun && line.is_opening();
            let has_all = sending.carrier().is_some();
            let patience = if is_opening { SECOND_AFTER } else { STUCK_AFTER };
            tokio::select! {
                sent = &mut first => return Ok(sent),
                // It moves, so the clock starts again.
                _ = progress.changed() => {}
                () = tokio::time::sleep(patience) => {
                    if has_all || (is_empty && !is_opening) {
                        return Ok(first.await);
                    }
                    break;
                }
            }
        }
        // Another request may have found a quicker connection meanwhile.
        let (now, its_line) = self.ready(Route::Raced).await?;
        let (other, its_line) = match its_line.is(&line) {
            true => {
                let its_line = Line::counted_by(&self.0.counts);
                (self.build(Route::Raced, &its_line).await?, its_line)
            }
            false => (now, its_line),
        };
        tracing::debug!(target: "net", "trying a second connection");
        let second = other.execute(carried_by(2).ok_or_else(not_copied)?);
        tokio::pin!(second);
        let mut progress = sending.progress();
        let carrier = async {
            match progress.wait_for(|now| now.carrier.is_some()).await.map(|now| now.carrier) {
                Ok(Some(carrier)) => carrier,
                _ => std::future::pending().await,
            }
        };
        // Whoever doesn't have the end of the request is let go. An error of one that never had it
        // leaves the other.
        let had_it = |number| sending.carrier() == Some(number);
        let sent = tokio::select! {
            biased;
            carrier = carrier => match carrier {
                1 => return Ok(first.await),
                _ => second.await,
            },
            sent = &mut first => match sent {
                Err(_) if !had_it(1) => second.await,
                sent => return Ok(sent),
            },
            sent = &mut second => match sent {
                Err(_) if !had_it(2) => return Ok(first.await),
                sent => sent,
            },
        };
        self.takes_over(&its_line, &other).await;
        Ok(sent)
    }

    /// Whether a connection for [`Net::send`] is being opened right now.
    pub fn is_opening(&self) -> bool {
        // Somebody holds it only while a client is made, and then a connection comes next.
        self.0
            .raced
            .try_lock()
            .map_or(true, |held| held.as_ref().is_some_and(|ready| ready.line.is_opening()))
    }

    /// Somebody between here and the server may read what is sent: a proxy, or a company whose own certificate
    /// has to be trusted. Not everybody there can read a packed request.
    pub fn is_opened_on_the_way(&self) -> bool {
        let settings = &self.0.settings;
        settings.https_proxy.is_some()
            || settings.http_proxy.is_some()
            || !settings.extra_certificates.is_empty()
    }

    /// How many connections [`Net::send`] opened so far, or tried to.
    pub fn connections(&self) -> u64 {
        self.0.counts.opened.load(Ordering::Relaxed)
    }

    /// How long it took to open the last of them that got ready.
    pub fn connected_in(&self) -> Duration {
        Duration::from_millis(self.0.counts.took_ms.load(Ordering::Relaxed))
    }

    /// Opens the connection to where this address leads, so that the first request finds it ready.
    /// Only the front page is asked for, without a key. Nothing is said about a failure: the request
    /// that needs it will.
    pub async fn open_early(&self, url: &str) {
        let Ok(mut page) = reqwest::Url::parse(url) else { return };
        page.set_path("/");
        page.set_query(None);
        if is_this_machine(&page) {
            return;
        }
        {
            let mut held = self.0.raced.lock().await;
            match &*held {
                Some(ready) if ready.used.0.elapsed() < POOL_IDLE => {
                    if ready.line.had_one() || ready.line.is_opening() {
                        return;
                    }
                }
                // Its connection was closed for being idle, and it can't race any more. A new one can.
                _ => *held = None,
            }
        }
        self.send(Request::new(reqwest::Method::HEAD, page)).await.ok();
    }

    async fn takes_over(&self, line: &Line, client: &Client) {
        let now = (Instant::now(), SystemTime::now());
        let ready =
            Ready { client: client.clone(), line: line.clone(), used: now, files: self.0.settings.dates() };
        *self.0.raced.lock().await = Some(ready);
    }

    async fn build(&self, route: Route, line: &Line) -> Result<Client, NetError> {
        let (settings, line) = (self.0.settings.clone(), line.clone());
        tokio::task::spawn_blocking(move || build(&settings, route, line))
            .await
            .map_err(|_| NetError::settings("Couldn't set up the network connection"))?
    }

    async fn get(&self, route: Route) -> Result<Client, NetError> {
        self.ready(route).await.map(|(client, _)| client)
    }

    async fn ready(&self, route: Route) -> Result<(Client, Line), NetError> {
        let held = match route {
            Route::Proxied => &self.0.routed,
            Route::Direct => &self.0.direct,
            Route::Public => &self.0.public,
            Route::Raced => &self.0.raced,
        };
        let mut held = held.lock().await;
        let now = (Instant::now(), SystemTime::now());
        let files = self.0.settings.dates();
        let ready = held.take().filter(|ready| {
            let (clock, wall) = ready.used;
            let wall = now.1.duration_since(wall).unwrap_or_default();
            !slept(now.0.duration_since(clock), wall) && ready.files == files
        });
        let (client, line) = match ready {
            Some(ready) => (ready.client, ready.line),
            None => {
                let line = Line::counted_by(&self.0.counts);
                (self.build(route, &line).await?, line)
            }
        };
        *held = Some(Ready { client: client.clone(), line: line.clone(), used: now, files });
        Ok((client, line))
    }

    /// What went wrong, in words a person can act on. Never contains a key or a password.
    pub fn explain(&self, url: &str, error: &reqwest::Error) -> NetError {
        failure::explain(url, error, has_route)
    }

    /// The error for an answer that wants to send us elsewhere, or `None` for any other.
    pub fn redirected(&self, response: &reqwest::Response) -> Option<NetError> {
        failure::redirected(response)
    }
}

/// The cause at the bottom of an error, for a sentence about an answer that broke off.
pub fn describe(error: &reqwest::Error) -> String {
    failure::innermost(error)
}

/// Whether the computer slept between two moments. One of the clocks stands still meanwhile, so
/// the age of a connection says nothing: the server has long forgotten it.
fn slept(clock: Duration, wall: Duration) -> bool {
    wall > clock + POOL_IDLE
}

/// Whether there is any way out of this computer. Nothing is sent: only the routes are looked at.
fn has_route() -> bool {
    let reaches =
        |from: &str, to: &str| std::net::UdpSocket::bind(from).is_ok_and(|socket| socket.connect(to).is_ok());
    // Addresses kept free for examples, so nobody is behind them.
    reaches("0.0.0.0:0", "192.0.2.1:9") || reaches("[::]:0", "[2001:db8::1]:9")
}

fn is_this_machine(url: &reqwest::Url) -> bool {
    let host = url.host_str().unwrap_or_default().trim_matches(['[', ']']).trim_end_matches('.');
    host == "localhost"
        || host.ends_with(".localhost")
        || host.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback() || ip.is_unspecified())
}

fn build(settings: &Settings, route: Route, line: Line) -> Result<Client, NetError> {
    let mut builder = builder(settings, route)?;
    if matches!(route, Route::Raced) {
        builder = builder.connector_layer(line);
    }
    builder.build().map_err(|error| {
        NetError::settings(format!("Couldn't set up the network connection: {}", failure::innermost(&error)))
    })
}

fn builder(settings: &Settings, route: Route) -> Result<ClientBuilder, NetError> {
    let mut builder = Client::builder()
        .user_agent(&settings.user_agent)
        .redirect(redirect::Policy::none())
        .connect_timeout(CONNECT_TIMEOUT)
        .pool_idle_timeout(POOL_IDLE)
        .http2_adaptive_window(true)
        .http2_keep_alive_interval(PING_EVERY)
        .http2_keep_alive_timeout(PING_EVERY);
    if matches!(route, Route::Public) {
        let proxies = [&settings.https_proxy, &settings.http_proxy];
        let hosts = proxies
            .into_iter()
            .flatten()
            .filter_map(|proxy| reqwest::Url::parse(proxy).ok()?.host_str().map(str::to_owned));
        builder = builder.dns_resolver(public::PublicOnly { proxies: hosts.collect() });
    }
    if matches!(route, Route::Direct) {
        builder = builder.no_proxy();
    } else {
        for proxy in proxies(settings)? {
            builder = builder.proxy(proxy);
        }
    }
    #[allow(unused_mut, reason = "only Linux adds to it")]
    let mut roots = extra_roots(settings)?;
    #[cfg(target_os = "linux")]
    roots.extend(mozilla::roots_when_missing(&openssl_probe::probe()));
    builder = builder.tls_certs_merge(roots);
    if let Some(path) = &settings.client_certificate {
        builder = builder.identity(identity(path)?);
    }
    Ok(builder)
}

/// What a person set for the network and whether it can be used, in words. A proxy is shown without
/// its password. Nothing is sent.
pub fn settings_in_words(settings: &Settings) -> Vec<(&'static str, Result<String, String>)> {
    let mut said = Vec::new();
    let addresses = [&settings.https_proxy, &settings.http_proxy].into_iter().flatten();
    let mut addresses: Vec<String> = addresses.map(|address| failure::shown(address)).collect();
    addresses.dedup();
    if !addresses.is_empty() {
        said.push((
            "Proxy",
            match (proxies(settings), &settings.no_proxy) {
                (Err(error), _) => Err(unusable(&error)),
                (Ok(_), Some(hosts)) => Ok(format!("{}, but not for {hosts}", addresses.join(" and "))),
                (Ok(_), None) => Ok(addresses.join(" and ")),
            },
        ));
    }
    for path in &settings.extra_certificates {
        said.push((
            "Certificates",
            match roots_in(path) {
                Err(error) => Err(unusable(&error)),
                Ok(roots) => Ok(format!("{}, {} in it", path.display(), roots.len())),
            },
        ));
    }
    if let Some(path) = &settings.client_certificate {
        let own = identity(path).map(|_| path.display().to_string());
        said.push(("Own certificate", own.map_err(|error| unusable(&error))));
    }
    said
}

fn unusable(error: &NetError) -> String {
    format!("can't be used. {}", error.message)
}

fn identity(path: &Path) -> Result<Identity, NetError> {
    let pem = fs::read(path).map_err(|e| NetError::file("client certificate", path, &e))?;
    Identity::from_pem(&pem).map_err(|_| {
        NetError::settings(format!(
            "{} must contain both a certificate and its private key in PEM format",
            path.display()
        ))
    })
}

/// None at all leaves the choice to the system's own proxy settings.
fn proxies(settings: &Settings) -> Result<Vec<Proxy>, NetError> {
    let excepted = settings.no_proxy.as_deref().and_then(NoProxy::from_string);
    let mut proxies = Vec::new();
    if let Some(address) = &settings.https_proxy {
        proxies.push(Proxy::https(address).map_err(|_| not_a_proxy("https_proxy", address))?);
    }
    if let Some(address) = &settings.http_proxy {
        proxies.push(Proxy::http(address).map_err(|_| not_a_proxy("http_proxy", address))?);
    }
    Ok(proxies.into_iter().map(|proxy| proxy.no_proxy(excepted.clone())).collect())
}

fn not_a_proxy(name: &str, address: &str) -> NetError {
    NetError::settings(format!(
        "Invalid proxy address in {name}: `{}`. Use a URL like http://proxy.example:3128.",
        failure::shown(address)
    ))
}

fn extra_roots(settings: &Settings) -> Result<Vec<Certificate>, NetError> {
    let mut roots = Vec::new();
    for path in &settings.extra_certificates {
        roots.extend(roots_in(path)?);
    }
    Ok(roots)
}

fn roots_in(path: &Path) -> Result<Vec<Certificate>, NetError> {
    let pem = fs::read(path).map_err(|e| NetError::file("certificate file", path, &e))?;
    let all = CertificateDer::pem_slice_iter(&pem).filter_map(Result::ok);
    // One odd certificate in a big bundle must not lock out the good ones.
    let good = all.filter(|der| RootCertStore::empty().add(der.clone()).is_ok());
    let roots: Vec<Certificate> = good.filter_map(|der| Certificate::from_der(&der).ok()).collect();
    if roots.is_empty() {
        return Err(NetError::settings(format!("Couldn't read a certificate from {}", path.display())));
    }
    Ok(roots)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// MODEL-053, MODEL-054
    #[test]
    fn a_connection_from_before_a_sleep_is_not_used_again() {
        let (second, hour) = (Duration::from_secs(1), Duration::from_secs(3_600));
        assert!(slept(second, hour), "the clock stood still");
        assert!(!slept(hour, hour), "then its age is known");
        assert!(!slept(second, second) && !slept(hour, second), "a clock that was set back is no sleep");
    }

    /// MODEL-061: the first address takes the connection attempt and never answers, as a broken
    /// IPv6 does. The queue of a listener that is full drops whoever comes next.
    #[tokio::test]
    #[cfg(target_os = "linux")]
    async fn an_address_that_never_answers_does_not_hold_up_the_one_that_works() {
        use tokio::net::{TcpListener, TcpSocket, TcpStream};
        let hole = TcpSocket::new_v6().unwrap();
        hole.bind("[::1]:0".parse().unwrap()).unwrap();
        let hole = hole.listen(0).unwrap();
        let ipv6 = hole.local_addr().unwrap();
        let mut waiting = Vec::new();
        while let Ok(Ok(stream)) =
            tokio::time::timeout(Duration::from_millis(300), TcpStream::connect(ipv6)).await
        {
            waiting.push(stream);
        }
        let works = TcpListener::bind(("127.0.0.1", ipv6.port())).await.unwrap();
        tokio::spawn(async move {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            let (mut stream, _) = works.accept().await.unwrap();
            assert!(stream.read(&mut [0; 4_096]).await.unwrap() > 0);
            let answer = b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\nok";
            stream.write_all(answer).await.unwrap();
        });
        let ipv4 = std::net::SocketAddr::from(([127, 0, 0, 1], ipv6.port()));
        let client = builder(&Settings::default(), Route::Direct)
            .unwrap()
            .resolve_to_addrs("two.example", &[ipv6, ipv4])
            .build()
            .unwrap();
        let asked = client.get(format!("http://two.example:{}/", ipv6.port())).send();
        // Half of what a connection may take: without a second try at once it ends in an error.
        let answer = tokio::time::timeout(CONNECT_TIMEOUT / 2, asked).await.unwrap().unwrap();
        assert_eq!(answer.text().await.unwrap(), "ok");
    }

    /// MODEL-057: no name can be found because there is no way out, and that is said.
    #[tokio::test]
    async fn a_computer_without_a_network_is_told_from_a_wrong_name() {
        let url = "https://nobody.invalid/v1";
        let error = Client::new().get(url).send().await.unwrap_err();
        let (without, with) =
            (failure::explain(url, &error, || false), failure::explain(url, &error, || true));
        assert_eq!((without.kind, with.kind), (FailureKind::Offline, FailureKind::UnknownName));
        assert!(without.may_retry() && without.message.contains("offline"), "{without}");
    }

    /// MODEL-069
    #[test]
    fn this_machine_is_recognised_in_every_form() {
        for url in [
            "http://localhost:1",
            "http://api.localhost",
            "http://127.0.0.1:11434/v1",
            "http://127.8.8.8",
            "http://[::1]:80",
            "http://0.0.0.0:8080",
        ] {
            assert!(is_this_machine(&reqwest::Url::parse(url).unwrap()), "{url}");
        }
        for url in ["http://localhost.example.com", "http://10.0.0.1", "https://example.com"] {
            assert!(!is_this_machine(&reqwest::Url::parse(url).unwrap()), "{url}");
        }
    }
}
