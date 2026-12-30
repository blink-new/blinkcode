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

mod failure;
<<<<<<< HEAD
mod public;
=======
#[cfg(target_os = "linux")]
mod mozilla;
>>>>>>> feat/tools-files
mod settings;

use std::{fs, sync::Arc, time::Duration};

pub use failure::{FailureKind, NetError};
pub use public::is_public;
pub use reqwest;
use reqwest::{Certificate, Client, Identity, NoProxy, Proxy, redirect};
use rustls::{
    RootCertStore,
    pki_types::{CertificateDer, pem::PemObject},
};
pub use settings::Settings;
use tokio::sync::OnceCell;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
/// A connection unused for this long may be dead without us knowing, so a new one is made.
const POOL_IDLE: Duration = Duration::from_secs(55);
const PING_EVERY: Duration = Duration::from_secs(10);

/// Cheap to clone; clones share their connections.
#[derive(Clone)]
pub struct Net(Arc<Inner>);

struct Inner {
    settings: Settings,
    routed: OnceCell<Client>,
    /// For this machine itself, which a proxy can't reach.
    direct: OnceCell<Client>,
    /// For pages a model picked: never this machine or the network around it.
    public: OnceCell<Client>,
}

#[derive(Clone, Copy)]
enum Route {
    Proxied,
    Direct,
    Public,
}

impl Net {
    /// Does no work: certificates are read when the first request needs them.
    pub fn new(settings: Settings) -> Self {
        Self(Arc::new(Inner {
            settings,
            routed: OnceCell::new(),
            direct: OnceCell::new(),
            public: OnceCell::new(),
        }))
    }

    /// Read certificates in the background, so the first request doesn't wait for them.
    /// Needs a running Tokio runtime. A problem shows up at the first request.
    pub fn warm_up(&self) {
        let net = self.clone();
        tokio::spawn(async move { net.get(Route::Proxied).await.map(drop).ok() });
    }

    /// The client for this address. It never follows a redirect: a key must not travel to a
    /// host nobody chose. See [`Net::redirected`].
    pub async fn client(&self, url: &str) -> Result<&Client, NetError> {
        let parsed = reqwest::Url::parse(url)
            .map_err(|_| NetError::settings(format!("`{}` is not a web address.", failure::shown(url))))?;
        if !matches!(parsed.scheme(), "http" | "https") {
            return Err(NetError::settings(format!(
                "`{}` must start with https:// or http://.",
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
    pub async fn public_client(&self) -> Result<&Client, NetError> {
        self.get(Route::Public).await
    }

    async fn get(&self, route: Route) -> Result<&Client, NetError> {
        let cell = match route {
            Route::Proxied => &self.0.routed,
            Route::Direct => &self.0.direct,
            Route::Public => &self.0.public,
        };
        cell.get_or_try_init(|| async {
            let settings = self.0.settings.clone();
            tokio::task::spawn_blocking(move || build(&settings, route))
                .await
                .map_err(|_| NetError::settings("The network could not be set up."))?
        })
        .await
    }

    /// What went wrong, in words a person can act on. Never contains a key or a password.
    pub fn explain(&self, url: &str, error: &reqwest::Error) -> NetError {
        failure::explain(url, error)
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

fn is_this_machine(url: &reqwest::Url) -> bool {
    let host = url.host_str().unwrap_or_default().trim_matches(['[', ']']).trim_end_matches('.');
    host == "localhost"
        || host.ends_with(".localhost")
        || host.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback() || ip.is_unspecified())
}

fn build(settings: &Settings, route: Route) -> Result<Client, NetError> {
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
        let pem = fs::read(path).map_err(|e| NetError::file("client certificate", path, &e))?;
        builder = builder.identity(Identity::from_pem(&pem).map_err(|_| {
            NetError::settings(format!(
                "{} must hold a certificate and its private key, both as PEM.",
                path.display()
            ))
        })?);
    }
    builder.build().map_err(|error| {
        NetError::settings(format!("The network could not be set up: {}", failure::innermost(&error)))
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
        "The proxy in {name} is not an address: `{}`. It looks like http://proxy.example:3128.",
        failure::shown(address)
    ))
}

fn extra_roots(settings: &Settings) -> Result<Vec<Certificate>, NetError> {
    let mut roots = Vec::new();
    for path in &settings.extra_certificates {
        let pem = fs::read(path).map_err(|e| NetError::file("certificate file", path, &e))?;
        let before = roots.len();
        for der in CertificateDer::pem_slice_iter(&pem).filter_map(Result::ok) {
            // One odd certificate in a big bundle must not lock out the good ones.
            if RootCertStore::empty().add(der.clone()).is_ok()
                && let Ok(root) = Certificate::from_der(&der)
            {
                roots.push(root);
            }
        }
        if roots.len() == before {
            return Err(NetError::settings(format!("{} holds no certificate we can read.", path.display())));
        }
    }
    Ok(roots)
}

#[cfg(test)]
mod tests {
    use super::*;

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
