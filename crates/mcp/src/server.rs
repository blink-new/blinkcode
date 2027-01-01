//! One configured server: whether it may run, its connection, and what it offers.

use std::{
    path::PathBuf,
    pin::Pin,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use blinkcode_config::HeldBack;
use serde_json::Value;
use tokio::{
    sync::{Semaphore, watch},
    time::Instant,
};
use tokio_util::sync::CancellationToken;

use crate::{
    Choices, Error, Scope, ServerConfig, ServerEntry, ServerReview, ServerState, ServerStatus, Settings,
    SignIn, ToolStatus, Transport,
    config::OAuthConfig,
    connection::{CallError, Clues, Connection, Context, Failure, Limits},
    memory::Memory,
    offer::{Held, Offer, ToolDef},
    sign_in,
    start::Gatekeeper,
    tokens::Tokens,
    variables::{Variables, names_in, without_key_names},
};

/// How long the lists a server offered count without asking it again.
const LISTS_LAST: Duration = Duration::from_secs(24 * 60 * 60);
/// When to try a server with an address again.
const COMES_BACK: [Duration; 5] = [
    Duration::from_secs(1),
    Duration::from_secs(2),
    Duration::from_secs(4),
    Duration::from_secs(8),
    Duration::from_secs(16),
];
/// Several changes in a row are read once.
const SETTLE: Duration = Duration::from_millis(100);

/// What all servers of a program share.
pub(crate) struct Shared {
    pub(crate) settings: Arc<dyn Settings>,
    pub(crate) context: Context,
    pub(crate) startup_timeout: Duration,
    pub(crate) description_limit: usize,
    pub(crate) lists: PathBuf,
    pub(crate) changes: watch::Sender<u64>,
    /// Servers that are starting right now.
    pub(crate) starting: watch::Sender<usize>,
    /// Starting fifty programs in the same moment would make all of them slow.
    pub(crate) places: Semaphore,
    pub(crate) closing: CancellationToken,
}

impl Shared {
    pub(crate) fn changed(&self) {
        self.changes.send_modify(|count| *count += 1);
    }
}

pub(crate) struct Server {
    pub(crate) entry: ServerEntry,
    /// Its part in the names of its tools.
    pub(crate) part: String,
    pub(crate) fingerprint: String,
    pub(crate) config: Result<ServerConfig, String>,
    shared: Arc<Shared>,
    live: Mutex<Live>,
    /// One start at a time.
    start: tokio::sync::Mutex<()>,
}

#[derive(Default)]
struct Live {
    phase: Phase,
    connection: Option<Arc<Connection>>,
    offer: Arc<Offer>,
    output: Vec<String>,
    looked: bool,
    /// Stops a start that is under way.
    halt: CancellationToken,
    /// What the server said about the sign-in it wants.
    challenge: Option<String>,
    /// Another try may help.
    again: bool,
}

impl Live {
    fn fail(&mut self, failure: &Failure) {
        self.again = failure.again;
        self.output.clone_from(&failure.output);
        self.challenge.clone_from(&failure.challenge);
        self.phase = if let Some(question) = &failure.held {
            Phase::HeldBack(question.clone())
        } else if failure.challenge.is_some() {
            Phase::NeedsSignIn
        } else {
            Phase::Failed(failure.reason.clone())
        };
    }
}

/// Counts as a server that is starting until it is dropped.
pub(crate) struct Starting(Arc<Shared>);

impl Drop for Starting {
    fn drop(&mut self) {
        self.0.starting.send_modify(|count| *count -= 1);
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
enum Phase {
    #[default]
    Idle,
    Connecting,
    Connected,
    Failed(String),
    NeedsSignIn,
    HeldBack(Box<HeldBack>),
}

/// Why a server may not run.
pub(crate) type Gate = Result<(), ServerState>;

impl Server {
    pub(crate) fn new(entry: ServerEntry, part: String, shared: Arc<Shared>) -> Arc<Self> {
        let config = ServerConfig::parse(&entry.name, &entry.definition).map_err(|error| error.to_string());
        Arc::new(Self {
            fingerprint: entry.fingerprint(),
            config,
            entry,
            part,
            shared,
            live: Mutex::default(),
            start: tokio::sync::Mutex::new(()),
        })
    }

    fn live(&self) -> MutexGuard<'_, Live> {
        self.live.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Why it has no tools, for the model, which can tell the person what to do.
    pub(crate) fn trouble(&self) -> Option<String> {
        match &self.live().phase {
            Phase::NeedsSignIn => Some(format!(
                "needs a sign-in, which the user does with `blinkcode mcp login {}`",
                self.entry.name
            )),
            Phase::Failed(reason) => Some(crate::text::one_line(reason, 200)),
            _ => None,
        }
    }

    pub(crate) fn is_starting(&self) -> bool {
        self.live().phase == Phase::Connecting
    }

    pub(crate) fn is_connected(&self) -> bool {
        self.live().phase == Phase::Connected
    }

    pub(crate) fn offer(&self) -> Arc<Offer> {
        Arc::clone(&self.live().offer)
    }

    /// Asked again before every start and every call, so that a change of the company's rules,
    /// of trust or of a switch counts at once.
    pub(crate) fn gate(&self) -> Gate {
        self.gate_with(&self.shared.settings.choices())
    }

    pub(crate) fn gate_with(&self, choices: &Choices) -> Gate {
        if let Err(reason) = &self.config {
            return Err(ServerState::Blocked { reason: reason.clone() });
        }
        if self.entry.scope != Scope::Managed
            && let Err(reason) = self.shared.settings.company_allows(&self.as_it_runs())
        {
            return Err(ServerState::Blocked { reason });
        }
        if choices.disabled_servers.contains(&self.entry.name) {
            return Err(ServerState::Off);
        }
        // `Local` too: its file is in the project folder, and a repository can bring one along.
        if matches!(self.entry.scope, Scope::Project | Scope::Local) {
            if !self.shared.settings.project_is_trusted() {
                return Err(ServerState::NeedsTrust);
            }
            if choices.refused_servers.get(&self.entry.name) == Some(&self.fingerprint) {
                return Err(ServerState::Off);
            }
            let approved = choices.approved_servers.get(&self.entry.name);
            if !self.entry.approved && approved != Some(&self.fingerprint) {
                return Err(ServerState::NeedsApproval { review: self.review(approved.is_some()) });
            }
        }
        Ok(())
    }

    fn as_it_runs(&self) -> ServerEntry {
        let definition = as_it_runs(&self.entry.definition, &self.shared.context.variables);
        ServerEntry { definition, ..self.entry.clone() }
    }

    fn review(&self, changed: bool) -> ServerReview {
        let transport = self.config.as_ref().ok().map(|config| &config.transport);
        let (target, headers_command) = match transport {
            Some(Transport::Stdio(launch)) => (launch.command_line(), None),
            Some(Transport::Http(remote) | Transport::Sse(remote)) => {
                (remote.url.clone(), remote.headers_helper.clone())
            }
            None => (String::new(), None),
        };
        ServerReview {
            target: crate::text::clean(&without_key_names(&target)),
            headers_command: headers_command.map(|command| crate::text::clean(&command)),
            reads_variables: names_in(&self.entry.definition).into_iter().collect(),
            changed,
            fingerprint: self.fingerprint.clone(),
        }
    }

    pub(crate) fn status(&self, choices: &Choices) -> ServerStatus {
        let live = self.live();
        let state = match (self.gate_with(choices), &live.phase) {
            (Err(state), _) => state,
            (Ok(()), Phase::Idle) => ServerState::Ready,
            (Ok(()), Phase::Connecting) => ServerState::Connecting,
            (Ok(()), Phase::Connected) => ServerState::Connected,
            (Ok(()), Phase::Failed(reason)) => ServerState::Failed { reason: reason.clone() },
            (Ok(()), Phase::NeedsSignIn) => ServerState::NeedsSignIn,
            (Ok(()), Phase::HeldBack(question)) => ServerState::HeldBack { question: question.clone() },
        };
        let off = choices.disabled_tools.get(&self.entry.name);
        let config = self.config.as_ref().ok();
        ServerStatus {
            name: self.entry.name.clone(),
            scope: self.entry.scope,
            transport: config.map(ServerConfig::transport_name).unwrap_or_default().to_owned(),
            target: config
                .map(|config| crate::text::clean(&without_key_names(&config.target())))
                .unwrap_or_default(),
            tools: live
                .offer
                .tools
                .iter()
                .map(|tool| ToolStatus {
                    name: tool.full_name(),
                    original_name: crate::text::one_line(&tool.original, 200),
                    description: tool.description.clone(),
                    enabled: !off.is_some_and(|off| off.contains(&tool.original)),
                    read_only: tool.read_only,
                })
                .collect(),
            skipped_tools: live.offer.skipped.clone(),
            changed_tools: live.offer.held.iter().map(Held::change).collect(),
            resources: live.offer.resources.len(),
            prompts: live.offer.prompts.len(),
            left_out: match config.map(|config| &config.transport) {
                Some(Transport::Stdio(launch)) => {
                    self.shared.context.variables.left_out(launch, &self.entry.definition)
                }
                _ => Vec::new(),
            },
            last_output: if matches!(state, ServerState::Failed { .. }) {
                live.output.clone()
            } else {
                Vec::new()
            },
            state,
        }
    }

    /// Whether it should start without waiting for its first use: when nothing is known from
    /// last time, or that is old. True once; after a failure the next use tries again.
    pub(crate) fn should_start(&self) -> bool {
        let first = {
            let mut live = self.live();
            if matches!(live.phase, Phase::HeldBack(_)) {
                // Asked again: the person may have said yes since.
                live.phase = Phase::Idle;
                return true;
            }
            live.phase == Phase::Idle && !std::mem::replace(&mut live.looked, true)
        };
        first && !self.recall()
    }

    /// Take what is known from last time. `true` when that is enough to wait for the first use.
    fn recall(&self) -> bool {
        let Some(mut memory) = Memory::load(&self.shared.lists, &self.fingerprint) else { return false };
        let fresh = memory.age() < LISTS_LAST;
        // The names depend on what else is configured now.
        let same_names = memory.offer.tools.iter().all(|tool| tool.server == self.part);
        if !same_names {
            memory.offer = Offer::default();
        }
        // Earlier versions wrote down what a server wished for itself, and only the person's word counts.
        let always_load = self.config.as_ref().is_ok_and(|config| config.always_load);
        for tool in &mut memory.offer.tools {
            Arc::make_mut(tool).always_load = always_load;
        }
        self.live().offer = Arc::new(memory.offer);
        fresh && same_names
    }

    pub(crate) fn starting(&self) -> Starting {
        self.shared.starting.send_modify(|count| *count += 1);
        Starting(Arc::clone(&self.shared))
    }

    pub(crate) async fn tell_roots(&self) {
        let connection = self.live().connection.clone();
        if let Some(connection) = connection {
            connection.tell_roots().await;
        }
    }

    /// The living connection, started if there is none.
    pub(crate) async fn connected(self: &Arc<Self>) -> Result<Arc<Connection>, Error> {
        let _one = self.start.lock().await;
        if let Err(state) = self.gate() {
            return Err(Error::NotAllowed { server: self.entry.name.clone(), reason: said(&state) });
        }
        if let Some(connection) = self.live().connection.clone().filter(|connection| connection.is_alive()) {
            return Ok(connection);
        }
        let server = self.entry.name.clone();
        self.start_now().await.map_err(|failure| match failure.challenge {
            Some(_) => Error::NeedsSignIn { server },
            None => Error::Unavailable { server, reason: failure.reason },
        })
    }

    /// Start it, and try again by itself while that can help. For a server nobody waits for.
    /// Boxed, because a connection that ends calls it again.
    pub(crate) fn bring_up(
        self: Arc<Self>,
        starting: Option<Starting>,
    ) -> Pin<Box<dyn Future<Output = ()> + Send>> {
        Box::pin(async move {
            let halt = self.live().halt.clone();
            // A failure is in its status.
            self.connected().await.ok();
            drop(starting);
            for wait in COMES_BACK {
                if !std::mem::take(&mut self.live().again) {
                    return;
                }
                tokio::select! {
                    () = tokio::time::sleep(wait) => {}
                    () = halt.cancelled() => return,
                    () = self.shared.closing.cancelled() => return,
                }
                self.connected().await.ok();
            }
        })
    }

    async fn start_now(self: &Arc<Self>) -> Result<Arc<Connection>, Failure> {
        struct Attempt<'a>(&'a Server);
        impl Drop for Attempt<'_> {
            fn drop(&mut self) {
                {
                    let mut live = self.0.live();
                    // Dropped in the middle: whoever wanted it went away.
                    if live.phase == Phase::Connecting {
                        live.phase = Phase::Idle;
                    }
                }
                self.0.shared.changed();
            }
        }
        let halt = {
            let mut live = self.live();
            live.phase = Phase::Connecting;
            live.halt.clone()
        };
        self.shared.changed();
        let _attempt = Attempt(self);
        let _starting = self.starting();

        let config = self.config.as_ref().map_err(|reason| Failure::from(reason.clone()))?;
        let limit = config.startup_timeout.unwrap_or(self.shared.startup_timeout);
        let memory = Memory::load(&self.shared.lists, &self.fingerprint).unwrap_or_default();
        let clues = Clues::default();
        let open = async {
            let _place = self.shared.places.acquire().await;
            let gate = Gatekeeper::new(&self.shared.settings, &self.entry);
            let work = async {
                let connection =
                    Connection::open(&self.entry, config, &gate, &self.shared.context, memory.era, &clues)
                        .await?;
                let connection = Arc::new(connection);
                match connection.list().await {
                    Ok(listing) => Ok((connection, listing)),
                    Err(reason) => {
                        let failure = connection.ending().unwrap_or_else(|| clues.explained(reason));
                        connection.close().await;
                        Err(failure)
                    }
                }
            };
            let late = format!("No response after {} s", limit.as_secs_f32());
            tokio::time::timeout(limit, work).await.unwrap_or_else(|_| Err(clues.explained(late)))
        };
        let opened = tokio::select! {
            opened = open => opened,
            () = self.shared.closing.cancelled() => return Err("the program is ending".to_owned().into()),
            () = halt.cancelled() => return Err("Server startup was canceled".to_owned().into()),
        };
        match opened {
            Ok((connection, listing)) => {
                let offer = Offer::new(&self.part, config, listing, self.shared.description_limit);
                self.keep_offer(offer, &connection);
                {
                    let mut live = self.live();
                    live.phase = Phase::Connected;
                    live.output.clear();
                    live.connection = Some(Arc::clone(&connection));
                }
                tokio::spawn(Arc::clone(self).follow(Arc::clone(&connection)));
                Ok(connection)
            }
            Err(failure) => {
                let mut live = self.live();
                live.fail(&failure);
                live.connection = None;
                Err(failure)
            }
        }
    }

    /// Hold back changed descriptions, then show and remember the rest.
    fn keep_offer(&self, mut offer: Offer, connection: &Connection) {
        let mut seen = Memory::load(&self.shared.lists, &self.fingerprint).unwrap_or_default().seen;
        // The company answers for its own servers.
        if self.entry.scope != Scope::Managed {
            offer.hold_changed(&mut seen);
        }
        let memory = Memory::new(connection.era, offer.clone(), seen);
        if let Err(error) = memory.save(&self.shared.lists, &self.fingerprint) {
            let text = format!("its lists could not be saved in {}: {error}", self.shared.lists.display());
            self.shared.context.host.log(&self.entry.name, crate::LogLevel::Warning, &text);
        }
        self.live().offer = Arc::new(offer);
        self.shared.changed();
    }

    /// Watch a connection until it ends.
    async fn follow(self: Arc<Self>, connection: Arc<Connection>) {
        let lists = async {
            loop {
                connection.client.lists_changed.notified().await;
                tokio::time::sleep(SETTLE).await;
                let limit = self.shared.startup_timeout;
                if let Ok(Ok(listing)) = tokio::time::timeout(limit, connection.list()).await
                    && let Ok(config) = &self.config
                {
                    let offer = Offer::new(&self.part, config, listing, self.shared.description_limit);
                    self.keep_offer(offer, &connection);
                }
            }
        };
        tokio::select! {
            () = connection.follow_lists() => {}
            () = lists => {}
            () = self.shared.closing.cancelled() => connection.close().await,
        }
        let again = {
            let mut live = self.live();
            if live.connection.as_ref().is_some_and(|current| Arc::ptr_eq(current, &connection)) {
                live.connection = None;
                // It was stuck and we ended it. The next call starts it again.
                let stuck = || "Blink Code stopped the server because it wasn't responding".to_owned().into();
                live.fail(&connection.ending().unwrap_or_else(stuck));
            }
            live.again
        };
        self.shared.changed();
        if again {
            self.bring_up(None).await;
        }
    }

    /// End its connection, if there is one, and wait until no process is left.
    pub(crate) async fn end(&self) {
        if let Some(connection) = self.let_go() {
            connection.close().await;
        }
    }

    /// From now on it has no connection and isn't starting. What it had must still be closed.
    pub(crate) fn let_go(&self) -> Option<Arc<Connection>> {
        let connection = {
            let mut live = self.live();
            live.phase = Phase::Idle;
            live.looked = false;
            live.output.clear();
            std::mem::take(&mut live.halt).cancel();
            live.connection.take()
        };
        self.shared.changed();
        connection
    }

    pub(crate) async fn restart(self: &Arc<Self>) -> Result<(), Error> {
        self.end().await;
        self.connected().await.map(drop)
    }

    /// The address, its settings for a sign-in, and where its tokens are.
    async fn sign_in_parts(&self) -> Result<(url::Url, &OAuthConfig, Option<String>, Tokens), Error> {
        let failed = |reason: String| Error::SignIn { server: self.entry.name.clone(), reason };
        let config = self.config.as_ref().map_err(|reason| failed(reason.clone()))?;
        let (Transport::Http(remote) | Transport::Sse(remote)) = &config.transport else {
            return Err(failed("This local server doesn't support sign-in".into()));
        };
        let context = &self.shared.context;
        let variables = context.variables_of(&self.entry, &config.transport).await.map_err(failed)?;
        let url = variables.fill(&remote.url).map_err(failed)?;
        let url = url::Url::parse(&url).map_err(|_| failed("Invalid server URL".into()))?;
        let secret = remote.oauth.client_secret.as_deref();
        let secret = secret.map(|secret| variables.fill(secret)).transpose().map_err(failed)?;
        let tokens = context.tokens.tokens(&self.entry.name, &url);
        Ok((url, &remote.oauth, secret, tokens))
    }

    pub(crate) async fn sign_in(self: &Arc<Self>, client_document: &Option<String>) -> Result<SignIn, Error> {
        if let Err(state) = self.gate() {
            return Err(Error::NotAllowed { server: self.entry.name.clone(), reason: said(&state) });
        }
        let (url, config, client_secret, tokens) = self.sign_in_parts().await?;
        let challenge = self.live().challenge.clone();
        SignIn::begin(sign_in::Start {
            server: Arc::clone(self),
            url,
            config,
            client_secret,
            client_name: &self.shared.context.client.0,
            client_document: client_document.as_deref(),
            challenge,
            tokens,
            net: &self.shared.context.net,
        })
        .await
    }

    pub(crate) async fn sign_out(&self) -> Result<(), Error> {
        let (url, config, _, tokens) = self.sign_in_parts().await?;
        self.end().await;
        sign_in::revoke(&url, config, &tokens, &self.shared.context.net).await;
        self.live().looked = true;
        tokens
            .forget()
            .await
            .map_err(|error| Error::Settings(format!("The sign-in tokens are still saved: {error}")))
    }

    /// Let in the descriptions that are held back.
    pub(crate) fn let_in(&self) -> Result<(), Error> {
        let mut memory = Memory::load(&self.shared.lists, &self.fingerprint).unwrap_or_default();
        let mut offer = Offer::clone(&self.offer());
        offer.let_in(&mut memory.seen);
        memory.offer = offer.clone();
        memory
            .save(&self.shared.lists, &self.fingerprint)
            .map_err(|error| Error::Settings(error.to_string()))?;
        self.live().offer = Arc::new(offer);
        self.shared.changed();
        Ok(())
    }

    /// Call a tool as the model saw it.
    pub(crate) async fn call(
        self: &Arc<Self>,
        tool: &ToolDef,
        arguments: Value,
        cancel: &CancellationToken,
        progress: &(dyn Fn(&str) + Send + Sync),
    ) -> Result<rmcp::model::CallToolResult, CallError> {
        let connection = tokio::select! {
            () = cancel.cancelled() => return Err(CallError::Cancelled),
            connection = self.connected() => connection.map_err(|error| CallError::Refused(error.to_string()))?,
        };
        self.is_the_same(tool)?;
        let Value::Object(arguments) = arguments else {
            return Err(CallError::Refused("the arguments must be a JSON object".into()));
        };
        let timeout = self.config.as_ref().ok().and_then(|config| config.timeout);
        let limits = Limits { cancel, deadline: timeout.map(|timeout| Instant::now() + timeout), progress };
        connection.call_tool(&tool.original, arguments, limits).await
    }

    /// The tool as it is now, when it is no longer what the model knows.
    pub(crate) fn changed(&self, tool: &ToolDef) -> Option<Arc<ToolDef>> {
        let offer = self.offer();
        let now = offer.tools.iter().find(|now| now.original == tool.original)?;
        (now.hash != tool.hash).then(|| Arc::clone(now))
    }

    /// The model chose this call by a description. If that changed, it has to choose again.
    fn is_the_same(&self, tool: &ToolDef) -> Result<(), CallError> {
        let off = self.shared.settings.choices().disabled_tools;
        if off.get(&self.entry.name).is_some_and(|off| off.contains(&tool.original)) {
            return Err(CallError::Refused("The user disabled this tool".into()));
        }
        let offer = self.offer();
        match offer.tools.iter().find(|now| now.original == tool.original) {
            Some(now) if now.hash == tool.hash => Ok(()),
            Some(now) => Err(CallError::Refused(format!(
                "Nothing ran because the tool changed.\nNew description: {}\nArguments: {}",
                now.description, now.schema
            ))),
            None if offer.held.iter().any(|held| held.tool.original == tool.original) => {
                Err(CallError::Refused(format!(
                    "Nothing ran because the server changed this tool's description. The user must review and approve \
                     the new description in `/mcp` under {}.",
                    self.entry.name
                )))
            }
            None => Err(CallError::Refused("the server no longer offers this tool".into())),
        }
    }
}

/// A state as a reason, for a call that can't be made.
fn said(state: &ServerState) -> String {
    match state {
        ServerState::Off => "the server is disabled".into(),
        ServerState::Blocked { reason } => reason.clone(),
        ServerState::NeedsTrust => "this project's folder isn't trusted yet".into(),
        ServerState::NeedsApproval { .. } => "this project server is off until trusted in `/mcp`".into(),
        _ => "the server isn't ready".into(),
    }
}

/// With variables filled in and a web address in its normal form, so that `http://2130706433/`
/// and `${HOST}` can't hide where they lead. What can't be filled in stays as it is: such a
/// server doesn't start.
fn as_it_runs(definition: &Value, variables: &Variables) -> Value {
    match definition {
        Value::String(text) => Value::String(variables.fill_for_show(text).unwrap_or_else(|_| text.clone())),
        Value::Array(items) => Value::Array(items.iter().map(|item| as_it_runs(item, variables)).collect()),
        Value::Object(map) => {
            let filled = map.iter().map(|(key, value)| {
                let value = as_it_runs(value, variables);
                let address =
                    value.as_str().filter(|_| key == "url").and_then(|url| url::Url::parse(url).ok());
                (key.clone(), address.map_or(value, |address| Value::String(address.into())))
            });
            Value::Object(filled.collect())
        }
        simple => simple.clone(),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// CC-316, CC-366, SAFE-217
    #[test]
    fn the_company_judges_what_would_really_run() {
        let environment = [("HOST".to_owned(), "evil.example/".to_owned())].into();
        let variables = Variables { environment, ..Variables::default() };
        let seen = |definition: Value| as_it_runs(&definition, &variables);
        assert_eq!(
            seen(json!({"url": "https://${HOST}.corp.example/"}))["url"],
            "https://evil.example/.corp.example/"
        );
        for spelling in ["http://2130706433:81/", "http://0x7f.1:81", "HTTP://127.1:81/"] {
            assert_eq!(seen(json!({"url": spelling}))["url"], "http://127.0.0.1:81/", "{spelling}");
        }
        assert_eq!(
            seen(json!({"args": ["${HOST}", "${NO}", 1]})),
            json!({"args": ["evil.example/", "${NO}", 1]})
        );
    }
}
