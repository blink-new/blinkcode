//! One configured server: whether it may run, its connection, and what it offers.

use std::{
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use serde_json::Value;
use tokio::{
    sync::{Semaphore, watch},
    time::Instant,
};
use tokio_util::sync::CancellationToken;

use crate::{
    Choices, Error, Policy, PolicyRule, Scope, ServerConfig, ServerEntry, ServerReview, ServerState,
    ServerStatus, Settings, ToolStatus, Transport,
    config::fingerprint,
    connection::{CallError, Clues, Connection, Context, Failure, Limits},
    memory::Memory,
    offer::{Held, Offer, ToolDef},
    variables::{Variables, names_in},
};

/// How long the lists a server offered count without asking it again.
const LISTS_LAST: Duration = Duration::from_secs(24 * 60 * 60);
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
}

/// Why a server may not run.
pub(crate) type Gate = Result<(), ServerState>;

impl Server {
    pub(crate) fn new(entry: ServerEntry, part: String, shared: Arc<Shared>) -> Arc<Self> {
        let config = ServerConfig::parse(&entry.name, &entry.definition).map_err(|error| error.to_string());
        Arc::new(Self {
            fingerprint: Self::fingerprint_of(&entry),
            config,
            entry,
            part,
            shared,
            live: Mutex::default(),
            start: tokio::sync::Mutex::new(()),
        })
    }

    pub(crate) fn fingerprint_of(entry: &ServerEntry) -> String {
        fingerprint(&serde_json::json!([entry.name, entry.scope, entry.definition]))
    }

    fn live(&self) -> MutexGuard<'_, Live> {
        self.live.lock().unwrap_or_else(PoisonError::into_inner)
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
        if let Some(reason) =
            forbidden(&self.shared.settings.policy(), &self.entry, &self.shared.context.variables)
        {
            return Err(ServerState::Blocked { reason });
        }
        if choices.disabled_servers.contains(&self.entry.name) {
            return Err(ServerState::Off);
        }
        if self.entry.scope == Scope::Project {
            if !self.shared.settings.project_is_trusted() {
                return Err(ServerState::NeedsTrust);
            }
            if choices.refused_servers.get(&self.entry.name) == Some(&self.fingerprint) {
                return Err(ServerState::Off);
            }
            let approved = choices.approved_servers.get(&self.entry.name);
            if approved != Some(&self.fingerprint) {
                return Err(ServerState::NeedsApproval { review: self.review(approved.is_some()) });
            }
        }
        Ok(())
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
            target: crate::text::clean(&target),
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
        };
        let off = choices.disabled_tools.get(&self.entry.name);
        let config = self.config.as_ref().ok();
        ServerStatus {
            name: self.entry.name.clone(),
            scope: self.entry.scope,
            transport: config.map(ServerConfig::transport_name).unwrap_or_default().to_owned(),
            target: config.map(|config| crate::text::clean(&config.target())).unwrap_or_default(),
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
        self.start_now()
            .await
            .map_err(|failure| Error::Unavailable { server: self.entry.name.clone(), reason: failure.reason })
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
            let work = async {
                let connection =
                    Connection::open(&self.entry.name, config, &self.shared.context, memory.era, &clues)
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
            let late = format!("it did not answer within {} s", limit.as_secs_f32());
            tokio::time::timeout(limit, work).await.unwrap_or_else(|_| Err(clues.explained(late)))
        };
        let opened = tokio::select! {
            opened = open => opened,
            () = self.shared.closing.cancelled() => return Err("the program is ending".to_owned().into()),
            () = halt.cancelled() => return Err("it was stopped while it started".to_owned().into()),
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
                live.phase = Phase::Failed(failure.reason.clone());
                live.output = failure.output.clone();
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
        let mut live = self.live();
        if live.connection.as_ref().is_some_and(|current| Arc::ptr_eq(current, &connection)) {
            live.connection = None;
            live.phase = match connection.ending() {
                Some(failure) => {
                    live.output = failure.output;
                    Phase::Failed(failure.reason)
                }
                // It was stuck and we ended it. The next call starts it again.
                None => Phase::Failed("it stopped answering and was ended".into()),
            };
        }
        drop(live);
        self.shared.changed();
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

    /// The model chose this call by a description. If that changed, it has to choose again.
    fn is_the_same(&self, tool: &ToolDef) -> Result<(), CallError> {
        let off = self.shared.settings.choices().disabled_tools;
        if off.get(&self.entry.name).is_some_and(|off| off.contains(&tool.original)) {
            return Err(CallError::Refused("this tool was switched off by the person".into()));
        }
        let offer = self.offer();
        match offer.tools.iter().find(|now| now.original == tool.original) {
            Some(now) if now.hash == tool.hash => Ok(()),
            Some(now) => Err(CallError::Refused(format!(
                "nothing was run, because the tool has changed. It is now: {}\nArguments: {}",
                now.description, now.schema
            ))),
            None if offer.held.iter().any(|held| held.tool.original == tool.original) => {
                Err(CallError::Refused(format!(
                    "nothing was run: the server changed the description of this tool, and the person has to read \
                     and approve it first (`/mcp`, then {})",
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
        ServerState::Off => "it is switched off".into(),
        ServerState::Blocked { reason } => reason.clone(),
        ServerState::NeedsTrust => "it comes from this project, and the folder isn't trusted yet".into(),
        ServerState::NeedsApproval { .. } => {
            "it comes from this project and waits for approval in `/mcp`".into()
        }
        _ => "it isn't ready".into(),
    }
}

/// The rules are held against the entry with its variables filled in: that is what would run.
fn forbidden(policy: &Policy, entry: &ServerEntry, variables: &Variables) -> Option<String> {
    if entry.scope == Scope::Managed {
        return None;
    }
    let filled = |value: &Value| {
        let text = value.as_str().unwrap_or_default();
        variables.fill(text).unwrap_or_else(|_| text.to_owned())
    };
    let command: Vec<String> = match entry.definition.get("command") {
        Some(command) => {
            let args = entry.definition.get("args").and_then(Value::as_array);
            std::iter::once(command).chain(args.into_iter().flatten()).map(filled).collect()
        }
        None => Vec::new(),
    };
    let url = entry.definition.get("url").map(filled);
    let names = |rule: &PolicyRule| match rule {
        PolicyRule::Name { server_name } => *server_name == entry.name,
        PolicyRule::Command { server_command } => !command.is_empty() && *server_command == command,
        PolicyRule::Url { server_url } => url.as_ref().is_some_and(|url| matches_url(server_url, url)),
    };
    if policy.denied.iter().any(names) {
        return Some("your company doesn't allow this server".into());
    }
    match &policy.allowed {
        Some(allowed) if !allowed.iter().any(names) => {
            Some("it is not among the servers your company allows".into())
        }
        _ => None,
    }
}

/// `*` stands for any text, but in the host never reaches into the path. Every way to write a
/// host counts as the same one.
fn matches_url(pattern: &str, url: &str) -> bool {
    let Ok(url) = url::Url::parse(url) else { return false };
    let (scheme, rest) = pattern.split_once("://").unwrap_or(("*", pattern));
    let (host, path) = rest.find('/').map_or((rest, ""), |slash| rest.split_at(slash));
    let port = url.port().map(|port| format!(":{port}")).unwrap_or_default();
    let query = url.query().map(|query| format!("?{query}")).unwrap_or_default();
    glob(&scheme.to_ascii_lowercase(), url.scheme())
        && glob(&host.to_ascii_lowercase(), &format!("{}{port}", url.host_str().unwrap_or_default()))
        && glob(if path.is_empty() { "/" } else { path }, &format!("{}{query}", url.path()))
}

fn glob(pattern: &str, text: &str) -> bool {
    let Some((start, more)) = pattern.split_once('*') else { return pattern == text };
    let Some(mut rest) = text.strip_prefix(start) else { return false };
    let (middle, end) = more.rsplit_once('*').unwrap_or(("", more));
    for piece in middle.split('*') {
        match rest.find(piece) {
            Some(at) => rest = &rest[at + piece.len()..],
            None => return false,
        }
    }
    rest.ends_with(end)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// CC-316, CC-366, SAFE-217
    #[test]
    fn the_company_decides_by_name_command_and_address() {
        let entry =
            |definition: Value| ServerEntry { name: "a".into(), scope: Scope::User, definition, file: None };
        let command = entry(json!({"command": "npx", "args": ["x"]}));
        let remote = entry(json!({"url": "https://MCP.corp.example/a"}));
        let variables = Variables {
            environment: [("HOST".to_owned(), "evil.example/".to_owned())].into(),
            project: None,
        };
        let forbidden = |policy: &Policy, entry: &ServerEntry| super::forbidden(policy, entry, &variables);
        let rules = |rules: Value| serde_json::from_value::<Vec<PolicyRule>>(rules).unwrap();
        let only = Policy {
            allowed: Some(rules(
                json!([{"serverCommand": ["npx", "x"]}, {"serverUrl": "https://*.corp.example/*"}]),
            )),
            denied: Vec::new(),
        };
        assert_eq!(forbidden(&only, &command), None);
        assert_eq!(forbidden(&only, &remote), None);
        for other in [
            json!({"command": "npx", "args": ["x", "y"]}),
            json!({"url": "https://evil.example/.corp.example/"}),
            json!({"url": "https://a.corp.example@evil.example/"}),
            json!({"url": "https://${HOST}.corp.example/"}),
        ] {
            assert!(forbidden(&only, &entry(other)).is_some());
        }
        let denied = Policy { allowed: None, denied: rules(json!([{"serverName": "a"}])) };
        assert!(forbidden(&denied, &command).unwrap().contains("company"));
        let local = Policy { allowed: None, denied: rules(json!([{"serverUrl": "http://127.0.0.1:*/*"}])) };
        for spelling in
            ["http://127.0.0.1:80/", "http://2130706433:81/x", "http://0x7f.1:81/", "HTTP://127.1:81/"]
        {
            let denied = forbidden(&local, &entry(json!({"url": spelling}))).is_some();
            assert_eq!(denied, spelling != "http://127.0.0.1:80/", "{spelling}");
        }
        let none = Policy { allowed: Some(Vec::new()), denied: Vec::new() };
        assert!(forbidden(&none, &command).is_some());
        assert!(forbidden(&none, &ServerEntry { scope: Scope::Managed, ..command }).is_none());
    }
}
