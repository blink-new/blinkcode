//! Servers with an address: what goes into a request, the transport of 2024, and saying in
//! plain words why one can't be reached.

use std::{collections::HashMap, error::Error as StdError, process::Stdio, sync::Arc, time::Duration};

use blinkcode_config::{Cleared, Program};
use blinkcode_net::{
    Net,
    reqwest::{
        self, Client, StatusCode,
        header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE, HeaderMap, HeaderName, HeaderValue, WWW_AUTHENTICATE},
    },
};
use rmcp::{
    ClientLifecycleMode, ClientServiceExt, RoleClient,
    service::{ClientInitializeError, RunningService, RxJsonRpcMessage, TxJsonRpcMessage},
    transport::{
        AuthClient, AuthError, StreamableHttpClientTransport, Transport,
        streamable_http_client::{
            AuthRequiredError, HttpStatusError, InsufficientScopeError, StreamableHttpClientTransportConfig,
            StreamableHttpError,
        },
    },
};
use serde_json::{Map, Value};
use tokio::sync::mpsc;
use tokio_util::task::AbortOnDropHandle;
use url::Url;

use crate::{
    Remote,
    client::Client as McpClient,
    connection::Failure,
    process::CHANGED,
    sign_in,
    start::Gatekeeper,
    text::one_line,
    tokens::TokenPlace,
    variables::{ReadyRemote, Variables},
    wire::{self, Decoded, MAX_MESSAGE},
};

const HELPER_TIME: Duration = Duration::from_secs(10);
const HELPER_OUTPUT: usize = 64 * 1024;

/// An address with everything a request to it carries.
#[derive(Clone)]
pub(crate) struct Site {
    pub(crate) url: Url,
    pub(crate) client: Client,
    headers: HeaderMap,
    net: Net,
    /// Signed in, when there are tokens.
    auth: Option<AuthClient<Client>>,
}

impl Site {
    pub(crate) async fn new(
        name: &str,
        remote: &Remote,
        gate: &Gatekeeper,
        variables: &Variables,
        net: &Net,
        place: &TokenPlace,
    ) -> Result<Self, Failure> {
        let ReadyRemote { url, headers } = variables.remote(remote)?;
        let client = net.client(&url).await.map_err(|error| error.message)?.clone();
        let url = Url::parse(&url).map_err(|_| "Invalid server URL".to_owned())?;
        let mut all = HeaderMap::new();
        for (name, value) in headers {
            add_header(&mut all, &name, &value)?;
        }
        if let Some(command) = &remote.headers_helper {
            for (header, value) in ask_helper(gate.clear().await?, command, name, &url, variables).await? {
                let value = value.as_str().map_or_else(|| value.to_string(), str::to_owned);
                add_header(&mut all, &header, &value)?;
            }
        }
        let mut auth = None;
        // A key in the settings is the person's choice; a sign-in doesn't replace it.
        if !all.contains_key(AUTHORIZATION) {
            let secret =
                remote.oauth.client_secret.as_deref().map(|secret| variables.fill(secret)).transpose()?;
            let tokens = place.tokens(name, &url);
            let manager = sign_in::saved(&url, &remote.oauth, secret, &tokens, net).await?;
            auth = manager.map(|manager| AuthClient::new(client.clone(), manager));
        }
        Ok(Self { url, client, headers: all, net: net.clone(), auth })
    }

    /// The token for one request, renewed when it is about to end.
    async fn token(&self) -> Result<Option<String>, AuthError> {
        let Some(auth) = &self.auth else { return Ok(None) };
        match auth.get_access_token().await {
            Ok(token) => Ok(Some(token)),
            // Without one the server says what it wants.
            Err(AuthError::AuthorizationRequired) => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Connect with the transport of today: each message is a request, and its answer comes back
    /// on it.
    pub(crate) async fn streamable(
        &self,
        client: Arc<McpClient>,
        mode: ClientLifecycleMode,
    ) -> Result<RunningService<RoleClient, Arc<McpClient>>, Box<ClientInitializeError>> {
        let headers: HashMap<_, _> =
            self.headers.iter().map(|(name, value)| (name.clone(), value.clone())).collect();
        let config = StreamableHttpClientTransportConfig::with_uri(self.url.as_str())
            .custom_headers(headers)
            .max_sse_event_size(MAX_MESSAGE)
            .max_json_response_size(MAX_MESSAGE)
            // A server that forgot the session forgot what the model did in it. That is for the
            // model to know, not to paper over.
            .reinit_on_expired_session(false);
        match self.auth.clone() {
            Some(auth) => {
                let transport = StreamableHttpClientTransport::with_client(auth, config);
                client.serve_with_lifecycle(transport, mode).await.map_err(Box::new)
            }
            None => {
                let transport = StreamableHttpClientTransport::with_client(self.client.clone(), config);
                client.serve_with_lifecycle(transport, mode).await.map_err(Box::new)
            }
        }
    }

    /// Open the transport of 2024. The first thing the server says is where to post.
    pub(crate) async fn sse(&self) -> Result<Sse, Failure> {
        let mut request = self.client.get(self.url.clone()).headers(self.headers.clone());
        if let Some(token) = self.token().await.map_err(|error| sign_in::explain(&error))? {
            request = request.bearer_auth(token);
        }
        let response = request.header(ACCEPT, "text/event-stream").send().await;
        let mut response = response.map_err(|error| self.explain(&error))?;
        if let Some(redirect) = self.net.redirected(&response) {
            return Err(redirect.message.into());
        }
        if let Some(challenge) = challenge(&response) {
            return Err(Failure::sign_in(challenge));
        }
        if !response.status().is_success() {
            return Err(self.http(response.status()).into());
        }
        let kind =
            response.headers().get(CONTENT_TYPE).and_then(|kind| kind.to_str().ok()).unwrap_or_default();
        if !kind.starts_with("text/event-stream") {
            return Err(format!("Expected an event stream but received {:?}", one_line(kind, 80)).into());
        }
        let mut events = Events::default();
        let post_to = loop {
            match events.next() {
                Ok(Some(event)) if event.kind == "endpoint" => break event.data,
                Ok(Some(_)) => {}
                Ok(None) => match response.chunk().await.map_err(|error| self.explain(&error))? {
                    Some(chunk) => events.push(&chunk),
                    None => {
                        return Err("The stream ended before the server supplied a message URL"
                            .to_owned()
                            .into());
                    }
                },
                Err(reason) => return Err(reason.into()),
            }
        };
        let post_to = self.url.join(&post_to).ok().filter(|post_to| post_to.origin() == self.url.origin());
        let Some(post_to) = post_to else {
            return Err("The server asked to forward messages to another server. Nothing was sent there."
                .to_owned()
                .into());
        };
        let (send, messages) = mpsc::channel(16);
        let reader = tokio::spawn(read_events(response, events, send));
        let post = Arc::new(Post { site: self.clone(), url: post_to });
        Ok(Sse { post, messages, _reader: AbortOnDropHandle::new(reader) })
    }

    fn explain(&self, error: &reqwest::Error) -> Failure {
        let error = self.net.explain(self.url.as_str(), error);
        Failure { again: error.may_retry(), ..Failure::from(error.message) }
    }

    fn status(&self, status: StatusCode) -> Failure {
        let host = self.url.host_str().unwrap_or("the server");
        let reason = match status.as_u16() {
            401 | 403 => {
                format!(
                    "{host} denied access (HTTP {}). Check the key in the server settings.",
                    status.as_u16()
                )
            }
            404 | 405 => {
                format!("No MCP server at this address (HTTP {}). Check the server URL.", status.as_u16())
            }
            300..=399 => format!("{host} redirected the request. Update the address in the server settings."),
            429 => format!("{host} is rate-limiting requests right now"),
            500.. => format!("{host} returned a server error (HTTP {})", status.as_u16()),
            code => format!("{host} rejected the request (HTTP {code})"),
        };
        let passing = status.is_server_error() || status.as_u16() == 429;
        Failure { again: passing, passing, ..Failure::from(reason) }
    }

    /// What is wrong with the network or the address, when that is what went wrong.
    pub(crate) fn trouble(&self, error: &(dyn StdError + 'static)) -> Option<Trouble> {
        let mut next = Some(error);
        while let Some(cause) = next {
            if let Some(required) = cause.downcast_ref::<AuthRequiredError>() {
                return Some(Trouble::Said(Failure::sign_in(required.www_authenticate_header.clone())));
            }
            if let Some(more) = cause.downcast_ref::<InsufficientScopeError>() {
                return Some(Trouble::Said(Failure::sign_in(more.www_authenticate_header.clone())));
            }
            if let Some(error) = cause.downcast_ref::<AuthError>() {
                return Some(Trouble::Said(sign_in::explain(error).into()));
            }
            if let Some(status) = cause.downcast_ref::<HttpStatusError>() {
                return StatusCode::from_u16(status.status).ok().map(|status| self.http(status));
            }
            if let Some(PostError::Status(status)) = cause.downcast_ref::<PostError>() {
                return Some(self.http(*status));
            }
            if let Some(error) = cause.downcast_ref::<reqwest::Error>() {
                return Some(Trouble::Said(self.explain(error)));
            }
            if let Some(error) = cause.downcast_ref::<StreamableHttpError<reqwest::Error>>() {
                match error {
                    StreamableHttpError::Client(error) => return Some(Trouble::Said(self.explain(error))),
                    StreamableHttpError::SessionExpired => {
                        let reason = "it has forgotten this session, so what was done in it is gone. The next call \
                                      starts a new one";
                        return Some(Trouble::Said(reason.to_owned().into()));
                    }
                    StreamableHttpError::ResponseBodyTooLarge { max_size } => {
                        let reason = format!("its answer is larger than {} MB", max_size / 1024 / 1024);
                        return Some(Trouble::Said(Failure { passing: true, ..Failure::from(reason) }));
                    }
                    // The SDK has the code only in this text.
                    StreamableHttpError::UnexpectedServerResponse(text) => {
                        let code = text.strip_prefix("HTTP ").and_then(|text| text.get(..3)?.parse().ok());
                        if let Some(status) = code.and_then(|code| StatusCode::from_u16(code).ok()) {
                            return Some(self.http(status));
                        }
                    }
                    _ => {}
                }
            }
            next = cause.source();
        }
        None
    }

    fn http(&self, status: StatusCode) -> Trouble {
        if status == StatusCode::UNAUTHORIZED && !self.headers.contains_key(AUTHORIZATION) {
            // Some servers forget to say where to sign in. There are fixed places to look.
            return Trouble::Said(Failure::sign_in(String::new()));
        }
        let failure = self.status(status);
        // What servers of 2024 answer to the transport of today.
        if matches!(status.as_u16(), 400 | 404 | 405) {
            Trouble::OtherTransport(failure)
        } else {
            Trouble::Said(failure)
        }
    }
}

pub(crate) enum Trouble {
    Said(Failure),
    /// It may still speak the transport of 2024.
    OtherTransport(Failure),
}

impl From<Trouble> for Failure {
    fn from(trouble: Trouble) -> Self {
        match trouble {
            Trouble::Said(failure) | Trouble::OtherTransport(failure) => failure,
        }
    }
}

fn challenge(response: &reqwest::Response) -> Option<String> {
    let header =
        response.headers().get(WWW_AUTHENTICATE).filter(|_| response.status() == StatusCode::UNAUTHORIZED)?;
    Some(String::from_utf8_lossy(header.as_bytes()).into_owned())
}

/// The value stays out of the error: it is often a key.
fn add_header(headers: &mut HeaderMap, name: &str, value: &str) -> Result<(), String> {
    let wrong = || {
        format!("the header {:?} can't be sent: it has characters that aren't allowed", one_line(name, 80))
    };
    let name = HeaderName::from_bytes(name.trim().as_bytes()).map_err(|_| wrong())?;
    let mut value = HeaderValue::from_str(value.trim()).map_err(|_| wrong())?;
    value.set_sensitive(true);
    headers.insert(name, value);
    Ok(())
}

#[cfg(unix)]
fn shell(command: &str) -> tokio::process::Command {
    let mut shell = tokio::process::Command::new("sh");
    shell.args(["-c", command]);
    shell
}

/// Handed over as it is written: `cmd` doesn't know the usual way to escape quotes.
#[cfg(windows)]
fn shell(command: &str) -> tokio::process::Command {
    let mut shell = tokio::process::Command::new("cmd");
    shell.raw_arg(format!("/D /S /C \"{command}\""));
    shell
}

/// Run the person's command that prints headers, such as a token that lives five minutes.
async fn ask_helper(
    cleared: Cleared,
    command: &str,
    server: &str,
    url: &Url,
    variables: &Variables,
) -> Result<Map<String, Value>, String> {
    let printed = cleared.start(async |program| {
        if program.args.is_some() || program.command != command {
            return Err(CHANGED.to_owned());
        }
        print_headers(&program, server, url, variables).await
    });
    printed.await.map_err(|error| error.to_string())
}

async fn print_headers(
    program: &Program,
    server: &str,
    url: &Url,
    variables: &Variables,
) -> Result<Map<String, Value>, String> {
    let command = variables.fill(&program.command)?;
    let mut shell = shell(&command);
    // The person may have a server and no folder of settings yet.
    std::fs::create_dir_all(&program.folder).ok();
    shell.current_dir(&program.folder).env_clear();
    shell.envs(variables.seen_away_from(program.away_from.as_deref())).envs(blinkcode_api::only_from_path());
    for prefix in ["BLINKCODE", "CLAUDE_CODE"] {
        shell
            .env(format!("{prefix}_MCP_SERVER_NAME"), server)
            .env(format!("{prefix}_MCP_SERVER_URL"), url.as_str());
    }
    shell.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).kill_on_drop(true);
    let output = async { blinkcode_api::Start::start(&mut shell)?.wait_with_output().await };
    let failed = |why: String| format!("the command for its headers {why}");
    let output = tokio::time::timeout(HELPER_TIME, output)
        .await
        .map_err(|_| failed(format!("took longer than {} s", HELPER_TIME.as_secs())))?
        .map_err(|error| failed(format!("could not be run: {error}")))?;
    if !output.status.success() {
        return Err(failed(format!("failed ({})", output.status)));
    }
    // What it printed may be a key, so it is not repeated.
    let printed = output.stdout.get(..output.stdout.len().min(HELPER_OUTPUT)).unwrap_or_default();
    serde_json::from_slice(printed)
        .map_err(|_| failed("must print a JSON object, such as {\"Authorization\": \"…\"}".into()))
}

/// The transport of 2024: one long stream from the server, and a second address to post to.
pub(crate) struct Sse {
    post: Arc<Post>,
    messages: mpsc::Receiver<RxJsonRpcMessage<RoleClient>>,
    _reader: AbortOnDropHandle<()>,
}

struct Post {
    site: Site,
    url: Url,
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum PostError {
    #[error("HTTP {0}")]
    Status(StatusCode),
    #[error("sign-in needed")]
    SignIn(#[source] AuthRequiredError),
    #[error("the request failed")]
    Request(#[from] reqwest::Error),
    #[error("the token could not be renewed")]
    Token(#[from] AuthError),
}

impl Transport<RoleClient> for Sse {
    type Error = PostError;

    fn send(
        &mut self,
        message: TxJsonRpcMessage<RoleClient>,
    ) -> impl Future<Output = Result<(), PostError>> + Send + 'static {
        let post = Arc::clone(&self.post);
        async move {
            let mut request = post.site.client.post(post.url.clone()).headers(post.site.headers.clone());
            if let Some(token) = post.site.token().await? {
                request = request.bearer_auth(token);
            }
            let response = request.json(&message).send().await?;
            if let Some(challenge) = challenge(&response) {
                return Err(PostError::SignIn(AuthRequiredError::new(challenge)));
            }
            if response.status().is_success() { Ok(()) } else { Err(PostError::Status(response.status())) }
        }
    }

    async fn receive(&mut self) -> Option<RxJsonRpcMessage<RoleClient>> {
        self.messages.recv().await
    }

    async fn close(&mut self) -> Result<(), PostError> {
        self.messages.close();
        Ok(())
    }
}

async fn read_events(
    mut response: reqwest::Response,
    mut events: Events,
    messages: mpsc::Sender<RxJsonRpcMessage<RoleClient>>,
) {
    let mut flow = wire::Flow::new();
    loop {
        match events.next() {
            Ok(Some(event)) if event.kind == "message" => {
                if let Decoded::Message(message) = wire::decode(event.data.as_bytes())
                    && messages.send(*message).await.is_err()
                {
                    return;
                }
            }
            Ok(Some(_)) => {}
            Ok(None) => match response.chunk().await {
                Ok(Some(chunk)) => {
                    flow.took(chunk.len());
                    events.push(&chunk);
                    flow.wait().await;
                }
                Ok(None) | Err(_) => return,
            },
            Err(_) => return,
        }
    }
}

#[derive(Debug, PartialEq)]
struct Event {
    kind: String,
    data: String,
}

/// Cuts a stream of bytes into events. Works on bytes until a line is whole, so a character that
/// arrives in two pieces stays whole too.
#[derive(Default)]
struct Events {
    buffer: Vec<u8>,
    /// Everything before this was looked at and holds no line end.
    searched: usize,
    kind: String,
    data: Option<String>,
    started: bool,
}

impl Events {
    fn push(&mut self, chunk: &[u8]) {
        self.buffer.extend_from_slice(chunk);
    }

    /// The next whole event, or `None` when more bytes are needed.
    fn next(&mut self) -> Result<Option<Event>, String> {
        let mut read = 0;
        let event = loop {
            let Some(end) =
                self.buffer[self.searched.max(read)..].iter().position(|byte| matches!(byte, b'\n' | b'\r'))
            else {
                self.searched = self.buffer.len() - read;
                break None;
            };
            let end = self.searched.max(read) + end;
            self.searched = 0;
            // `\r` may be the first half of `\r\n`, whose second half hasn't come yet.
            let width = match self.buffer.get(end..end + 2) {
                Some(b"\r\n") => 2,
                None if self.buffer[end] == b'\r' => {
                    self.searched = end - read;
                    break None;
                }
                _ => 1,
            };
            let line = String::from_utf8_lossy(&self.buffer[read..end]).into_owned();
            read = end + width;
            let line = if std::mem::replace(&mut self.started, true) {
                &*line
            } else {
                line.trim_start_matches('\u{feff}')
            };
            if line.is_empty() {
                let kind = std::mem::take(&mut self.kind);
                if let Some(data) = self.data.take() {
                    break Some(Event { kind: if kind.is_empty() { "message".into() } else { kind }, data });
                }
                continue;
            }
            let (field, value) = line.split_once(':').unwrap_or((line, ""));
            let value = value.strip_prefix(' ').unwrap_or(value);
            match field {
                "event" => self.kind = value.to_owned(),
                "data" => match &mut self.data {
                    Some(data) => {
                        data.push('\n');
                        data.push_str(value);
                    }
                    None => self.data = Some(value.to_owned()),
                },
                _ => {}
            }
        };
        self.buffer.drain(..read);
        if self.buffer.len() + self.data.as_ref().map_or(0, String::len) > MAX_MESSAGE {
            return Err(format!("it sent an event larger than {} MB", MAX_MESSAGE / 1024 / 1024));
        }
        Ok(event)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(events: &mut Events) -> Vec<(String, String)> {
        std::iter::from_fn(|| events.next().unwrap()).map(|event| (event.kind, event.data)).collect()
    }

    /// SAFE-179
    #[test]
    fn a_stream_reads_the_same_however_it_is_cut() {
        let text = "\u{feff}event: endpoint\r\ndata: /post\r\n\r\n: ping\r\rdata: {\"a\":\ndata: \"\u{1f600}\"}\n\nid: 1\n\nevent: x\ndata\n\n";
        let expected = [("endpoint", "/post"), ("message", "{\"a\":\n\"\u{1f600}\"}"), ("x", "")];
        for size in 1..text.len() {
            let mut events = Events::default();
            let mut found = Vec::new();
            for chunk in text.as_bytes().chunks(size) {
                events.push(chunk);
                found.extend(all(&mut events));
            }
            let found: Vec<(&str, &str)> = found.iter().map(|(kind, data)| (&**kind, &**data)).collect();
            assert_eq!(found, expected, "in pieces of {size}");
        }
    }

    /// SAFE-180
    #[test]
    fn an_endless_event_ends_the_stream() {
        let mut events = Events::default();
        let chunk = vec![b'x'; 1024 * 1024];
        let failed = (0..40).any(|_| {
            events.push(&chunk);
            events.next().is_err()
        });
        assert!(failed);
        assert!(events.buffer.len() <= MAX_MESSAGE + chunk.len());
    }

    #[test]
    fn a_header_that_cannot_be_sent_is_named_without_its_value() {
        let mut headers = HeaderMap::new();
        add_header(&mut headers, "X-Key", "hunter2").unwrap();
        assert!(!format!("{headers:?}").contains("hunter2"), "{headers:?}");
        let error = add_header(&mut headers, "X-Key", "hunter2\nHost: evil").unwrap_err();
        assert!(error.contains("X-Key") && !error.contains("hunter2"), "{error}");
    }
}
