//! Signing in to a server with OAuth, in the browser of the person, here or on another machine.
//!
//! The SDK does discovery, registration, PKCE and the exchange, and checks the issuer. What is
//! ours: the page the browser comes back to, the state, and which addresses may be asked.

use std::{io, net::Ipv4Addr, net::Ipv6Addr, sync::Arc, time::Duration};

use blinkcode_net::Net;
use rmcp::transport::{
    AuthorizationManager, AuthorizationSession, OAuthAddressPolicy, WWWAuthenticateParams,
    auth::{AuthError, AuthorizationMetadata, OAuthClientConfig},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::mpsc,
};
use tokio_util::task::AbortOnDropHandle;
use url::Url;

use crate::{
    Error,
    config::OAuthConfig,
    oauth_http::{OAuthHttp, is_safe},
    server::Server,
    text::one_line,
    tokens::{Kept, Tokens},
};

/// Longer than any page takes, and short enough not to leave a port open for ever.
const WAIT: Duration = Duration::from_secs(15 * 60);
const BROWSER_PATIENCE: Duration = Duration::from_secs(5);
const MAX_REQUEST: usize = 16 * 1024;

/// A sign-in that waits for the person. Open [`url`](Self::url) in their browser, or show it
/// when the program runs over SSH, then call [`finish`](Self::finish). Dropping it stops
/// listening and forgets the attempt.
pub struct SignIn {
    server: Arc<Server>,
    session: AuthorizationSession,
    metadata: AuthorizationMetadata,
    tokens: Tokens,
    callback: Url,
    state: String,
    answers: tokio::sync::Mutex<mpsc::Receiver<Url>>,
    pasted: mpsc::Sender<Url>,
    _listening: Vec<AbortOnDropHandle<()>>,
}

impl std::fmt::Debug for SignIn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SignIn").field("server", &self.server.entry.name).finish_non_exhaustive()
    }
}

pub(crate) struct Start<'a> {
    pub(crate) server: Arc<Server>,
    pub(crate) url: Url,
    pub(crate) config: &'a OAuthConfig,
    pub(crate) client_secret: Option<String>,
    pub(crate) client_name: &'a str,
    pub(crate) client_document: Option<&'a str>,
    /// What the server said when it refused us.
    pub(crate) challenge: Option<String>,
    pub(crate) tokens: Tokens,
    pub(crate) net: &'a Net,
}

impl SignIn {
    pub(crate) async fn begin(start: Start<'_>) -> Result<Self, Error> {
        let name = start.server.entry.name.clone();
        let failed = |reason: String| Error::SignIn { server: name.clone(), reason };
        let mut manager =
            manager(&start.url, start.config, start.net).await.map_err(|error| failed(explain(&error)))?;
        let challenge = start.challenge.as_deref().filter(|challenge| !challenge.is_empty());
        let resolution = manager.resolve_metadata_from_challenge(challenge).await;
        let metadata = resolution.map_err(|error| failed(explain(&error)))?.metadata;
        let endpoints = [Some(&metadata.token_endpoint), metadata.registration_endpoint.as_ref()];
        for endpoint in endpoints.into_iter().flatten() {
            if !Url::parse(endpoint).is_ok_and(|endpoint| is_safe(&endpoint)) {
                return Err(failed(format!("{} is not https", one_line(endpoint, 100))));
            }
        }
        manager.set_metadata(metadata.clone());

        let (listeners, port) = listen(start.config.callback_port.unwrap_or(0))
            .await
            .map_err(|error| failed(format!("no port for the way back from the browser: {error}")))?;
        let callback =
            Url::parse(&format!("http://localhost:{port}/callback")).map_err(|e| failed(e.to_string()))?;

        let client = register(&mut manager, &start, &metadata, callback.as_str()).await;
        let client_secret = client.map_err(|error| failed(explain(&error)))?;
        let mut scopes = scopes(&start, challenge).await;
        if scopes.is_empty() {
            scopes = manager.select_initial_scopes(&[]).await;
        }
        let scopes: Vec<&str> = scopes.iter().map(String::as_str).collect();
        manager.set_credential_store(start.tokens.clone());
        let page = manager.get_authorization_url(&scopes).await.map_err(|error| failed(explain(&error)))?;
        let session = AuthorizationSession::for_scope_upgrade(manager, page, callback.as_str());

        let page = Url::parse(session.get_authorization_url()).map_err(|error| failed(error.to_string()))?;
        // Opening a page is a request too: a server must not point the browser at this machine or
        // at the router.
        if let Err(reason) = http(&start.url, start.config, start.net).check(&page).await {
            return Err(failed(format!("its sign-in page was not opened: {reason}")));
        }
        let state = value(&page, "state").ok_or_else(|| failed("the sign-in has no state".into()))?;
        let (pasted, answers) = mpsc::channel(4);
        let listening = listeners
            .into_iter()
            .map(|listener| {
                let door = Door { port, state: state.clone(), answers: pasted.clone() };
                AbortOnDropHandle::new(tokio::spawn(door.keep(listener)))
            })
            .collect();
        start.tokens.expect(client_secret, metadata.clone());
        Ok(Self {
            server: start.server,
            session,
            metadata,
            tokens: start.tokens,
            callback,
            state,
            answers: tokio::sync::Mutex::new(answers),
            pasted,
            _listening: listening,
        })
    }

    pub fn server(&self) -> &str {
        &self.server.entry.name
    }

    /// The page of the sign-in server.
    pub fn url(&self) -> &str {
        self.session.get_authorization_url()
    }

    /// The address the browser ended on, pasted by a person whose browser runs on another
    /// machine and can't reach this one. A wrong address is refused and the wait goes on.
    pub fn paste(&self, address: &str) -> Result<(), Error> {
        let refused = |reason: &str| Err(self.failed(reason.to_owned()));
        let Ok(address) = Url::parse(address.trim()) else {
            return refused(
                "that is not a web address. Copy the whole line from the address bar of the browser",
            );
        };
        if (address.origin(), address.path()) != (self.callback.origin(), self.callback.path()) {
            return refused("that is not the page the sign-in ends on. It begins with http://localhost");
        }
        if value(&address, "state").as_deref() != Some(&self.state) {
            return refused("that page belongs to another sign-in. Open the address shown here");
        }
        // Full or closed only when an answer came already.
        self.pasted.try_send(address).ok();
        Ok(())
    }

    /// Wait until the browser comes back or an address is pasted, then get and save the tokens.
    /// Says where they are: a file is something the person must hear about.
    pub async fn finish(&self) -> Result<Kept, Error> {
        let mut answers = self.answers.lock().await;
        let answer = tokio::time::timeout(WAIT, answers.recv()).await;
        let Ok(Some(answer)) = answer else {
            return Err(self.failed("nobody finished it within 15 minutes. Please start again".into()));
        };
        if let Some(error) = value(&answer, "error") {
            // Words of a server that isn't the one we asked are not shown.
            let from_there = value(&answer, "iss").is_none_or(|issuer| Some(issuer) == self.metadata.issuer);
            return Err(self.failed(match (from_there, error.as_str()) {
                (false, _) => "the answer came from another sign-in server".into(),
                (true, "access_denied") => "it was declined".into(),
                (true, error) => format!("the sign-in server says {:?}", one_line(error, 100)),
            }));
        }
        let exchanged = self.session.handle_callback_url(answer.as_str()).await;
        exchanged.map_err(|error| self.failed(explain(&error)))?;
        let kept = self.tokens.kept().unwrap_or(Kept::Keychain);
        self.server.restart().await.map(|()| kept)
    }

    fn failed(&self, reason: String) -> Error {
        Error::SignIn { server: self.server.entry.name.clone(), reason }
    }
}

/// Become a client of the sign-in server: with the id the person gave, with our published
/// document, or by registering. Gives the client's secret, if there is one.
async fn register(
    manager: &mut AuthorizationManager,
    start: &Start<'_>,
    metadata: &AuthorizationMetadata,
    callback: &str,
) -> Result<Option<String>, AuthError> {
    let knows_documents = metadata.additional_fields.get("client_id_metadata_document_supported");
    let document = start.client_document.filter(|_| knows_documents == Some(&true.into()));
    if let Some(id) = start.config.client_id.as_deref().or(document) {
        let mut client = OAuthClientConfig::new(id, callback).with_application_type("native");
        let secret = start.client_secret.clone().filter(|_| start.config.client_id.is_some());
        if let Some(secret) = &secret {
            client = client.with_client_secret(secret);
        }
        manager.configure_client(client)?;
        return Ok(secret);
    }
    let scopes: Vec<&str> = start.config.scopes.iter().map(String::as_str).collect();
    Ok(manager.register_client(start.client_name, callback, &scopes).await?.client_secret)
}

/// The scopes to ask for, or none to take what the server names. A server that wants more later
/// gets the old ones too, or the new token could do less than the last one.
async fn scopes(start: &Start<'_>, challenge: Option<&str>) -> Vec<String> {
    let mut scopes = start.config.scopes.clone();
    let wanted = challenge.map(|challenge| WWWAuthenticateParams::parse(challenge, &start.url));
    if let Some(wanted) = wanted.filter(WWWAuthenticateParams::is_insufficient_scope) {
        if let Some(record) = start.tokens.record().await {
            scopes.extend(record.credentials.granted_scopes);
        }
        scopes.extend(wanted.scope.unwrap_or_default().split_whitespace().map(str::to_owned));
        scopes.sort();
        scopes.dedup();
    }
    scopes
}

fn http(url: &Url, config: &OAuthConfig, net: &Net) -> OAuthHttp {
    let mut policy = OAuthAddressPolicy::new(url);
    if config.allow_private_addresses {
        policy = policy.allowing_private_addresses();
    }
    OAuthHttp { net: net.clone(), policy }
}

async fn manager(url: &Url, config: &OAuthConfig, net: &Net) -> Result<AuthorizationManager, AuthError> {
    let mut manager = if config.allow_private_addresses {
        let mut manager = AuthorizationManager::new_allowing_private_addresses(url.clone()).await?;
        // The only way in the SDK to allow these. Our client follows no redirect at all.
        let client =
            net.client(url.as_str()).await.map_err(|error| AuthError::InternalError(error.message))?;
        manager.with_client(client.clone())?;
        manager
    } else {
        let http = Arc::new(http(url, config, net));
        AuthorizationManager::new_with_oauth_http_client(url.clone(), http).await?
    };
    if let Some(issuer) = &config.issuer {
        manager.set_expected_issuer(issuer)?;
    }
    Ok(manager)
}

/// The tokens for a connection, ready to renew themselves. `None` when there are none.
pub(crate) async fn saved(
    url: &Url,
    config: &OAuthConfig,
    client_secret: Option<String>,
    tokens: &Tokens,
    net: &Net,
) -> Result<Option<AuthorizationManager>, String> {
    let Some(record) = tokens.record().await else { return Ok(None) };
    let mut manager = manager(url, config, net).await.map_err(|error| explain(&error))?;
    manager.set_credential_store(tokens.clone());
    // Ask again where to sign in: if that is another server now, these tokens are not for it.
    let ready = match manager.initialize_from_store().await {
        Ok(ready) => ready,
        // It can't be asked now. The tokens may still be good.
        Err(_) => {
            let Some(metadata) = record.metadata.clone() else { return Ok(None) };
            manager.set_metadata(metadata);
            manager.initialize_from_store().await.map_err(|error| explain(&error))?
        }
    };
    if !ready {
        return Ok(None);
    }
    if let Some(secret) = client_secret.or(record.client_secret) {
        let client = OAuthClientConfig::new(record.credentials.client_id, url.as_str());
        manager.configure_client(client.with_client_secret(secret)).map_err(|error| explain(&error))?;
    }
    Ok(Some(manager))
}

/// Tell the sign-in server that a token is no longer needed. Nothing depends on the answer.
pub(crate) async fn revoke(url: &Url, config: &OAuthConfig, tokens: &Tokens, net: &Net) {
    let Some(record) = tokens.record().await else { return };
    let endpoint = record.metadata.and_then(|metadata| {
        Url::parse(metadata.additional_fields.get("revocation_endpoint")?.as_str()?).ok()
    });
    let token = record.credentials.token_response.and_then(|token| {
        let token = serde_json::to_value(token).ok()?;
        Some(token.get("refresh_token").or(token.get("access_token"))?.as_str()?.to_owned())
    });
    let (Some(endpoint), Some(token)) = (endpoint, token) else { return };
    let body = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("token", &token)
        .append_pair("client_id", &record.credentials.client_id)
        .finish();
    let http = http(url, config, net);
    tokio::time::timeout(Duration::from_secs(5), http.post_form(&endpoint, body)).await.ok();
}

pub(crate) fn explain(error: &AuthError) -> String {
    match error {
        AuthError::AuthorizationServerMismatch { .. }
        | AuthError::AuthorizationServerMissingIssuer { .. } => {
            "the answer doesn't come from the sign-in server we asked. Nothing was sent to it".into()
        }
        AuthError::PkceUnsupported => {
            "its sign-in server doesn't support PKCE with S256, which MCP requires".into()
        }
        AuthError::NoAuthorizationSupport => "the server doesn't say where to sign in".into(),
        AuthError::RegistrationFailed(_) => format!(
            "its sign-in server doesn't let new programs register ({}). Register Blink Code there by hand and put \
             the id into `oauth.clientId`",
            whole(error)
        ),
        AuthError::CredentialStoreError(reason) => {
            format!("the tokens could not be saved: {}", one_line(reason, 300))
        }
        error => whole(error),
    }
}

/// The SDK keeps the reason in the source of its error.
fn whole(error: &AuthError) -> String {
    let mut text = error.to_string();
    let mut next = std::error::Error::source(error);
    while let Some(cause) = next {
        let cause_text = cause.to_string();
        if !text.contains(&cause_text) {
            text.push_str(&format!(": {cause_text}"));
        }
        next = cause.source();
    }
    one_line(&text, 400)
}

fn value(url: &Url, name: &str) -> Option<String> {
    let mut found = url.query_pairs().filter(|(key, _)| key == name).map(|(_, value)| value.into_owned());
    // Twice is a trick: each side would look at another one.
    found.next().filter(|_| found.next().is_none())
}

/// Both loopback addresses, because browsers disagree on what `localhost` is. If somebody else
/// holds the port on one of them, they would get the code.
async fn listen(port: u16) -> io::Result<(Vec<TcpListener>, u16)> {
    let mut last = io::Error::from(io::ErrorKind::AddrInUse);
    for _ in 0..20 {
        let four = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await?;
        let found = four.local_addr()?.port();
        match TcpListener::bind((Ipv6Addr::LOCALHOST, found)).await {
            Ok(six) => return Ok((vec![four, six], found)),
            Err(error) if error.kind() == io::ErrorKind::AddrInUse => last = error,
            // A machine without IPv6.
            Err(_) => return Ok((vec![four], found)),
        }
        if port != 0 {
            break;
        }
    }
    Err(last)
}

/// The small web server the browser comes back to.
#[derive(Clone)]
struct Door {
    port: u16,
    state: String,
    answers: mpsc::Sender<Url>,
}

impl Door {
    async fn keep(self, listener: TcpListener) {
        let mut open = tokio::task::JoinSet::new();
        loop {
            while open.try_join_next().is_some() {}
            if open.len() >= 32 {
                open.join_next().await;
            }
            match listener.accept().await {
                Ok((stream, _)) => {
                    let door = self.clone();
                    open.spawn(
                        async move { tokio::time::timeout(BROWSER_PATIENCE, door.answer(stream)).await },
                    );
                }
                // Out of file handles, most likely.
                Err(_) => tokio::time::sleep(Duration::from_millis(50)).await,
            }
        }
    }

    async fn answer(self, mut stream: TcpStream) -> io::Result<()> {
        let mut head = Vec::new();
        while !head.windows(4).any(|window| window == b"\r\n\r\n") {
            if head.len() > MAX_REQUEST || stream.read_buf(&mut head).await? == 0 {
                return Ok(());
            }
        }
        let (status, text, answer) = self.look(&String::from_utf8_lossy(&head));
        // Only our own words: nothing of the request is repeated.
        let body = format!(
            "<!doctype html><meta charset=utf-8><title>Blink Code</title><meta name=color-scheme content=\"light \
             dark\"><body style=\"font:18px system-ui;display:grid;place-content:center;height:90vh\"><p>{text}</p>"
        );
        let page = format!(
            "HTTP/1.1 {status}\r\ncontent-type: text/html; charset=utf-8\r\ncontent-length: {}\r\ncache-control: \
             no-store\r\nreferrer-policy: no-referrer\r\ncontent-security-policy: default-src 'none'; style-src \
             'unsafe-inline'\r\nconnection: close\r\n\r\n{body}",
            body.len()
        );
        // The page first: the answer ends the sign-in, and with it this server.
        stream.write_all(page.as_bytes()).await?;
        stream.shutdown().await?;
        if let Some(answer) = answer {
            // Closed or full when there was an answer already.
            self.answers.try_send(answer).ok();
        }
        Ok(())
    }

    fn look(&self, head: &str) -> (&'static str, &'static str, Option<Url>) {
        const NOTHING: (&str, &str, Option<Url>) =
            ("404 Not Found", "Nothing here. Go back to the terminal.", None);
        let mut lines = head.split("\r\n");
        let mut first = lines.next().unwrap_or_default().split(' ');
        let (method, target) = (first.next().unwrap_or_default(), first.next().unwrap_or_default());
        let host = lines
            .filter_map(|line| line.split_once(':'))
            .find(|(name, _)| name.eq_ignore_ascii_case("host"))
            .map(|(_, value)| value.trim().to_ascii_lowercase());
        // A page elsewhere can point a name of its own at this computer. The Host gives it away.
        let ours = ["localhost", "127.0.0.1", "[::1]"].map(|name| format!("{name}:{}", self.port));
        if !host.is_some_and(|host| ours.contains(&host)) {
            return ("403 Forbidden", "Not allowed.", None);
        }
        let Ok(url) = Url::parse(&format!("http://localhost:{}{target}", self.port)) else { return NOTHING };
        if method != "GET" || url.path() != "/callback" {
            return NOTHING;
        }
        if value(&url, "state").as_deref() != Some(&self.state) {
            return (
                "403 Forbidden",
                "This is not the sign-in that is waiting. Go back to the terminal.",
                None,
            );
        }
        ("200 OK", "Thank you. You can close this page and go back to the terminal.", Some(url))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// SAFE-181, SAFE-182, SAFE-198
    #[test]
    fn only_the_browser_of_this_sign_in_gets_through() {
        let door = Door { port: 9, state: "right".into(), answers: mpsc::channel(1).0 };
        let ask = |line: &str, host: &str| {
            let (status, _, answer) = door.look(&format!("{line} HTTP/1.1\r\nHost: {host}\r\n\r\n"));
            assert_eq!(answer.is_some(), status == "200 OK");
            status[..3].to_owned()
        };
        assert_eq!(ask("GET /callback?code=a&state=right", "localhost:9"), "200");
        assert_eq!(ask("GET /callback?code=a&state=right", "127.0.0.1:9"), "200");
        assert_eq!(ask("GET /callback?code=a&state=wrong", "localhost:9"), "403");
        assert_eq!(ask("GET /callback?code=a", "localhost:9"), "403");
        assert_eq!(ask("GET /callback?code=a&state=wrong&state=right", "localhost:9"), "403");
        assert_eq!(ask("GET /callback?code=a&state=right", "evil.example:9"), "403");
        assert_eq!(ask("POST /callback?code=a&state=right", "localhost:9"), "404");
        assert_eq!(ask("GET /other?code=a&state=right", "localhost:9"), "404");
    }
}
