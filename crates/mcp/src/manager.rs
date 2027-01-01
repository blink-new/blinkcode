use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{Arc, PoisonError, RwLock, atomic::AtomicU64},
    time::Duration,
};

use blinkcode_net::Net;
use blinkcode_protocol::{McpName, Message, Part, Role, ToolContent};
use serde_json::{Map, Value};
use tokio::{
    sync::{Semaphore, watch},
    time::Instant,
};
use tokio_util::{sync::CancellationToken, task::TaskTracker};

use crate::{
    Error, Host, SecretPlace, ServerStatus, Settings, SignIn, ToolSearch, Toolset,
    connection::{CallError, Context, Limits},
    content::Shelf,
    names::{Written, full_name, server_parts},
    offer::{Offer, PromptDef, ToolDef},
    server::{Server, Shared},
    tokens::TokenPlace,
    variables::Variables,
};

/// Programs and connections that start at the same time.
const SIDE_BY_SIDE: usize = 16;

/// Limits and places. The defaults suit a person at a terminal.
#[derive(Clone)]
pub struct Options {
    /// Our name and version, as servers see them.
    pub client: (String, String),
    /// The folders a server is told it may work in. The first one is the project, where servers
    /// start.
    pub roots: Vec<PathBuf>,
    /// Where `${NAME}` in an entry comes from. A server that is a program gets only what its
    /// entry names, and what every program needs, such as `PATH`.
    pub environment: BTreeMap<String, String>,
    /// Keeps what servers offered last time.
    pub data_dir: PathBuf,
    /// Where results go that are too large for the model. The tools that read files must be allowed
    /// to read it. Give each session its own, or one reads what another was told. Absent, it is a
    /// folder in `data_dir` that is cleared after a week.
    pub results: Option<PathBuf>,
    pub startup_timeout: Duration,
    /// How long a call may stay silent. Progress starts it again, and it stands still while the
    /// person answers a question of the server.
    pub silence_timeout: Duration,
    /// A call that takes longer goes on in the background, and the model is told when it is done.
    pub background_after: Option<Duration>,
    /// Characters of one result the model gets. The rest goes to a file it can read.
    pub result_limit: usize,
    /// Characters of one description.
    pub description_limit: usize,
    pub tool_search: ToolSearch,
    /// Tell servers that they may ask for a model's answer. Each request still asks the person.
    pub sampling: bool,
    /// How servers with an address are reached.
    pub net: Net,
    /// Where sign-ins and keys are. Without it they go to private files in the data folder.
    pub secrets: Option<SecretPlace>,
    /// Where our client document is published. Sign-in servers that support it then need no
    /// registration.
    pub client_document: Option<String>,
}

impl Options {
    /// The defaults, with the environment of this process.
    pub fn new(data_dir: PathBuf) -> Self {
        let text = |value: std::ffi::OsString| value.to_string_lossy().into_owned();
        Self {
            client: ("Blink Code".into(), env!("CARGO_PKG_VERSION").into()),
            roots: Vec::new(),
            environment: std::env::vars_os().map(|(name, value)| (text(name), text(value))).collect(),
            data_dir,
            results: None,
            // The first start of many downloads them.
            startup_timeout: Duration::from_secs(120),
            silence_timeout: Duration::from_secs(300),
            background_after: Some(Duration::from_secs(120)),
            result_limit: 50_000,
            description_limit: 2_048,
            tool_search: ToolSearch::default(),
            sampling: true,
            net: Net::new(blinkcode_net::Settings::from_env()),
            secrets: None,
            client_document: None,
        }
    }
}

/// Every server of this program. Cheap to clone; all clones are the same connections.
///
/// An agent that brings servers of its own gets an `Mcp` of its own, shut down with the agent.
/// Dropping the last clone ends every server too, but without waiting for it.
#[derive(Clone)]
pub struct Mcp {
    pub(crate) inner: Arc<Inner>,
}

pub(crate) struct Inner {
    shared: Arc<Shared>,
    pub(crate) shelf: Shelf,
    /// Where older versions kept the results of all sessions together.
    shared_results: Shelf,
    pub(crate) background_after: Option<Duration>,
    /// How many calls went on in the background. The id a model gives a call can come twice.
    pub(crate) in_background: AtomicU64,
    tool_search: ToolSearch,
    client_document: Option<String>,
    /// By their part in tool names.
    servers: RwLock<BTreeMap<String, Arc<Server>>>,
    tasks: TaskTracker,
}

impl Drop for Inner {
    fn drop(&mut self) {
        self.shared.closing.cancel();
    }
}

impl Mcp {
    /// Reads nothing and starts nothing.
    pub fn new(settings: Arc<dyn Settings>, host: Arc<dyn Host>, options: Options) -> Self {
        let place = options.data_dir.join("mcp");
        let secrets = options.secrets.unwrap_or_else(|| SecretPlace::new(None, &options.data_dir));
        let context = Context {
            client: options.client,
            tokens: TokenPlace::new(secrets, Arc::clone(&host)),
            host,
            variables: Arc::new(Variables {
                environment: options.environment,
                project: options.roots.first().cloned(),
                keys: BTreeMap::new(),
            }),
            roots: Arc::new(RwLock::new(options.roots)),
            sampling: options.sampling,
            silence_timeout: options.silence_timeout,
            net: options.net,
        };
        let shared = Shared {
            settings,
            context,
            startup_timeout: options.startup_timeout,
            description_limit: options.description_limit,
            lists: place.join("servers"),
            changes: watch::Sender::new(0),
            starting: watch::Sender::new(0),
            places: Semaphore::new(SIDE_BY_SIDE),
            closing: CancellationToken::new(),
        };
        let shared_results = place.join("results");
        let inner = Inner {
            shared: Arc::new(shared),
            shelf: Shelf::new(
                options.results.unwrap_or_else(|| shared_results.clone()),
                options.result_limit,
            ),
            shared_results: Shelf::new(shared_results, options.result_limit),
            background_after: options.background_after,
            in_background: AtomicU64::new(0),
            tool_search: options.tool_search,
            client_document: options.client_document,
            servers: RwLock::default(),
            tasks: TaskTracker::new(),
        };
        Self { inner: Arc::new(inner) }
    }

    /// Begin, after the first frame. Returns at once: servers connect side by side in the
    /// background, and one whose tools are known from last time waits for its first use.
    /// Needs a running Tokio runtime, as everything below does.
    pub fn start(&self) {
        let shared = self.inner.shared_results.clone();
        self.inner.tasks.spawn_blocking(move || shared.sweep());
        self.reload();
    }

    /// Whether a server is connecting right now.
    pub fn is_starting(&self) -> bool {
        *self.inner.shared.starting.borrow() > 0
    }

    /// Wait until no server is connecting any more, at most this long. For a headless run,
    /// whose first request should already have the tools.
    pub async fn settled(&self, limit: Duration) {
        let mut starting = self.inner.shared.starting.subscribe();
        // A server that takes longer is simply not there yet.
        tokio::time::timeout(limit, starting.wait_for(|count| *count == 0)).await.ok();
    }

    /// Counts up when anything in [`servers`](Self::servers) changed.
    pub fn changes(&self) -> watch::Receiver<u64> {
        self.inner.shared.changes.subscribe()
    }

    /// Every configured server, sorted by name.
    pub fn servers(&self) -> Vec<ServerStatus> {
        let choices = self.inner.shared.settings.choices();
        let written = self.inner.written();
        let servers = self.inner.all();
        let mut servers: Vec<_> = servers.iter().map(|server| server.status(&choices, &written)).collect();
        servers.sort_by(|a, b| a.name.cmp(&b.name));
        servers
    }

    /// The tools for one session or agent. `context_window` is that of its model, in tokens:
    /// descriptions that would fill more than a tenth of it are loaded on demand.
    pub fn toolset(&self, context_window: u64) -> Toolset {
        Toolset::new(Arc::downgrade(&self.inner), self.inner.tool_search, context_window)
    }

    /// Read the settings again: start what is new or allowed now, end what is gone or switched
    /// off, restart what changed. The others don't notice.
    pub fn reload(&self) {
        self.inner.take_settings();
    }

    /// End this server and start it again. The others don't notice.
    pub async fn restart(&self, server: &str) -> Result<(), Error> {
        self.inner.known(server)?.restart().await
    }

    /// Switch a server on or off, now and for later sessions. Off ends its process. A server of
    /// a project still needs its approval.
    pub async fn set_server_enabled(&self, server: &str, enabled: bool) -> Result<(), Error> {
        let found = self.inner.known(server)?;
        let name = found.entry.name.clone();
        self.inner.shared.settings.change_choices(&mut |choices| {
            if enabled {
                choices.disabled_servers.remove(&name);
                // Refusing it was the other way to switch it off.
                choices.refused_servers.remove(&name);
            } else {
                choices.disabled_servers.insert(name.clone());
            }
        })?;
        if !enabled {
            found.end().await;
        }
        self.reload();
        Ok(())
    }

    /// Switch one tool on or off, now and for later sessions. `tool` is any of its names.
    pub async fn set_tool_enabled(&self, server: &str, tool: &str, enabled: bool) -> Result<(), Error> {
        let server = self.inner.known(server)?;
        let offer = server.offer();
        let written = self.inner.written();
        let found = offer.tools.iter().find(|def| {
            def.original == tool
                || def.full_name() == tool
                || written.tool(&def.server, &def.original).all().iter().any(|whole| whole == tool)
        });
        // A tool that is gone can still be switched on again, by the server's name for it.
        let original = found.map_or(tool, |def| def.original.as_str()).to_owned();
        if found.is_none() && !enabled {
            return Err(Error::Invalid(format!(
                "the MCP server {:?} has no tool {tool:?}",
                server.entry.name
            )));
        }
        self.inner.shared.settings.change_choices(&mut |choices| {
            let off = choices.disabled_tools.entry(server.entry.name.clone()).or_default();
            if enabled {
                off.remove(&original);
            } else {
                off.insert(original.clone());
            }
            choices.disabled_tools.retain(|_, off| !off.is_empty());
        })?;
        self.inner.shared.changed();
        Ok(())
    }

    /// The person read the [`ServerReview`](crate::ServerReview) with this fingerprint and
    /// decided. Refused when the entry changed since.
    pub async fn approve_server(&self, server: &str, fingerprint: &str, approved: bool) -> Result<(), Error> {
        self.reload();
        let found = self.inner.known(server)?;
        if found.fingerprint != fingerprint {
            return Err(Error::NotAllowed {
                server: found.entry.name.clone(),
                reason: "the server entry changed during review. Review it again in `/mcp`.".into(),
            });
        }
        let name = found.entry.name.clone();
        self.inner.shared.settings.change_choices(&mut |choices| {
            let (to, from) = if approved {
                (&mut choices.approved_servers, &mut choices.refused_servers)
            } else {
                (&mut choices.refused_servers, &mut choices.approved_servers)
            };
            from.remove(&name);
            to.insert(name.clone(), fingerprint.to_owned());
        })?;
        self.reload();
        Ok(())
    }

    /// The person read the changed descriptions and accepts them.
    pub async fn approve_tools(&self, server: &str) -> Result<(), Error> {
        self.inner.known(server)?.let_in()
    }

    /// Begin a sign-in with OAuth. Also works for a server that is connected already.
    pub async fn sign_in(&self, server: &str) -> Result<SignIn, Error> {
        self.inner.known(server)?.sign_in(&self.inner.client_document).await
    }

    /// Delete the saved tokens of this server, tell its sign-in server, and disconnect it.
    pub async fn sign_out(&self, server: &str) -> Result<(), Error> {
        self.inner.known(server)?.sign_out().await
    }

    /// What can be mentioned with `@`, for completion.
    pub fn resources(&self) -> Vec<Resource> {
        self.inner.resources()
    }

    /// Read a mention such as `server:docs://intro`, or `None` when no server has that name.
    /// The server reads it. An address like `file:///…` is never opened on this machine.
    pub async fn read_mention(&self, mention: &str) -> Option<Result<Vec<ToolContent>, Error>> {
        let (server, uri) = mention
            .match_indices(':')
            .filter_map(|(at, _)| Some((self.inner.by_name(&mention[..at])?, &mention[at + 1..])))
            .next_back()?;
        let content = self.inner.read(&server, uri, "mention", &CancellationToken::new()).await;
        Some(content.map_err(|error| unavailable(&server, error)))
    }

    /// The prompts of all servers, as commands.
    pub fn prompts(&self) -> Vec<Prompt> {
        let written = self.inner.written();
        let mut prompts = Vec::new();
        for server in self.inner.allowed() {
            let offer = server.offer();
            let commands = commands(&server, &offer, &written);
            prompts.extend(offer.prompts.iter().zip(commands).map(|(prompt, command)| {
                Prompt {
                    command,
                    server: server.entry.name.clone(),
                    title: prompt.title.clone(),
                    description: prompt.description.clone(),
                    arguments: prompt
                        .arguments
                        .iter()
                        .map(|(name, description, required)| PromptArgument {
                            name: name.clone(),
                            description: description.clone(),
                            required: *required,
                        })
                        .collect(),
                }
            }));
        }
        prompts
    }

    /// Run the command `mcp__server__prompt` with the text typed after it, and get the messages
    /// to send. Words fill the arguments in order, and the last one takes the rest.
    pub async fn run_prompt(&self, command: &str, arguments: &str) -> Result<Vec<Message>, Error> {
        let command = command.trim_start_matches('/');
        let written = self.inner.written();
        let mut found = self.inner.allowed().into_iter().filter_map(|server| {
            let offer = server.offer();
            let at = commands(&server, &offer, &written).iter().position(|known| known == command)?;
            Some((offer.prompts[at].clone(), server))
        });
        let (prompt, server) =
            found.next().ok_or_else(|| Error::Invalid(format!("there is no prompt named {command:?}")))?;
        let arguments = prompt_arguments(&prompt, arguments)?;
        let connection = server.connected().await?;
        let limits = Limits { cancel: &CancellationToken::new(), deadline: None, progress: &|_| {} };
        let result = connection.get_prompt(&prompt.original, arguments, limits).await;
        let result = result.map_err(|error| unavailable(&server, error))?;
        let messages = result.messages.into_iter().map(|message| Message {
            role: match message.role {
                rmcp::model::Role::Assistant => Role::Assistant,
                _ => Role::User,
            },
            parts: self
                .inner
                .shelf
                .block("prompt", message.content)
                .into_iter()
                .map(|content| match content {
                    ToolContent::Text { text } => Part::Text { text },
                    ToolContent::Image { media_type, data } => Part::Image { media_type, data },
                })
                .collect(),
        });
        Ok(messages.collect())
    }

    /// The folders changed, for example after `/add-dir`.
    pub fn set_roots(&self, roots: Vec<PathBuf>) {
        *self.inner.shared.context.roots.write().unwrap_or_else(PoisonError::into_inner) = roots;
        for server in self.inner.all() {
            self.inner.tasks.spawn(async move { server.tell_roots().await });
        }
    }

    /// End every server: ask first, then force. Within two seconds no process of theirs, nor
    /// any process they started, is left.
    pub async fn shutdown(&self) {
        self.inner.shared.closing.cancel();
        let servers =
            std::mem::take(&mut *self.inner.servers.write().unwrap_or_else(PoisonError::into_inner));
        for server in servers.into_values() {
            self.inner.tasks.spawn(async move { server.end().await });
        }
        self.inner.tasks.close();
        self.inner.tasks.wait().await;
    }
}

impl Inner {
    pub(crate) fn all(&self) -> Vec<Arc<Server>> {
        self.servers.read().unwrap_or_else(PoisonError::into_inner).values().cloned().collect()
    }

    /// The servers that may run, whether they do or not.
    pub(crate) fn allowed(&self) -> Vec<Arc<Server>> {
        let choices = self.shared.settings.choices();
        self.all().into_iter().filter(|server| server.gate_with(&choices).is_ok()).collect()
    }

    /// How people write the tools of the servers that may run.
    pub(crate) fn written(&self) -> Written {
        let servers = self.allowed();
        Written::new(servers.iter().map(|server| (&*server.part, &server.entry, server.offer())))
    }

    pub(crate) fn by_part(&self, part: &str) -> Option<Arc<Server>> {
        self.servers.read().unwrap_or_else(PoisonError::into_inner).get(part).cloned()
    }

    pub(crate) fn by_name(&self, name: &str) -> Option<Arc<Server>> {
        self.all().into_iter().find(|server| server.entry.name == name)
    }

    fn known(&self, name: &str) -> Result<Arc<Server>, Error> {
        self.by_name(name).or_else(|| self.by_part(name)).ok_or_else(|| Error::UnknownServer {
            name: name.to_owned(),
            known: self.all().iter().map(|server| server.entry.name.clone()).collect(),
        })
    }

    /// Every tool a model may use now, in a fixed order.
    pub(crate) fn tools(&self) -> Vec<Arc<ToolDef>> {
        let off = self.shared.settings.choices().disabled_tools;
        let mut tools = Vec::new();
        for server in self.allowed() {
            let off = off.get(&server.entry.name);
            let offer = server.offer();
            let on = offer.tools.iter().filter(|tool| !off.is_some_and(|off| off.contains(&tool.original)));
            tools.extend(on.cloned());
        }
        tools
    }

    pub(crate) fn resources(&self) -> Vec<Resource> {
        let mut resources = Vec::new();
        for server in self.allowed() {
            let name = &server.entry.name;
            resources.extend(server.offer().resources.iter().map(|resource| Resource {
                mention: format!("{name}:{}", resource.uri),
                server: name.clone(),
                uri: resource.uri.clone(),
                title: resource.title.clone(),
                description: resource.description.clone(),
                media_type: resource.media_type.clone(),
            }));
        }
        resources
    }

    pub(crate) async fn read(
        &self,
        server: &Arc<Server>,
        uri: &str,
        id: &str,
        cancel: &CancellationToken,
    ) -> Result<Vec<ToolContent>, CallError> {
        let connection = tokio::select! {
            () = cancel.cancelled() => return Err(CallError::Cancelled),
            connection = server.connected() => connection.map_err(|error| CallError::Refused(error.to_string()))?,
        };
        let timeout = server.config.as_ref().ok().and_then(|config| config.timeout);
        let limits =
            Limits { cancel, deadline: timeout.map(|timeout| Instant::now() + timeout), progress: &|_| {} };
        let result = connection.read_resource(uri, limits).await?;
        Ok(self.shelf.resource(id, result.contents))
    }

    /// Bring the servers in line with the settings.
    fn take_settings(&self) {
        if self.shared.closing.is_cancelled() {
            return;
        }
        // The strongest scope wins; the same name further down is not used.
        let mut entries: BTreeMap<String, crate::ServerEntry> = BTreeMap::new();
        for entry in self.shared.settings.servers() {
            match entries.get(&entry.name) {
                Some(other) if other.scope <= entry.scope => {}
                _ => drop(entries.insert(entry.name.clone(), entry)),
            }
        }
        let parts = server_parts(entries.values().map(|entry| (&*entry.name, entry.scope)));
        let mut ended = Vec::new();
        {
            let mut servers = self.servers.write().unwrap_or_else(PoisonError::into_inner);
            let mut before = std::mem::take(&mut *servers);
            for (name, entry) in entries {
                let part = parts[&name].clone();
                let server = match before.remove(&part) {
                    Some(server)
                        if server.fingerprint == entry.fingerprint()
                            && server.entry.approved == entry.approved =>
                    {
                        server
                    }
                    other => {
                        ended.extend(other);
                        Server::new(entry, part.clone(), Arc::clone(&self.shared))
                    }
                };
                servers.insert(part, server);
            }
            ended.extend(before.into_values());
        }
        let choices = self.shared.settings.choices();
        for server in self.all() {
            if server.gate_with(&choices).is_err() {
                ended.push(server);
            } else if server.should_start() {
                // Counted from now on, so that `settled` waits for it.
                let starting = server.starting();
                self.tasks.spawn(server.bring_up(Some(starting)));
            }
        }
        for connection in ended.iter().filter_map(|server| server.let_go()) {
            self.tasks.spawn(async move { connection.close().await });
        }
        self.shared.changed();
    }
}

/// The command for each prompt of a server. No provider sees it, so it is the whole name, unless that could be another
/// one, too.
fn commands(server: &Server, offer: &Offer, written: &Written) -> Vec<String> {
    let names: Vec<_> =
        offer.prompts.iter().map(|prompt| written.tool(&server.part, &prompt.original)).collect();
    let whole: Vec<String> = names.iter().map(McpName::whole).collect();
    let is_alone =
        |at: usize| !names[at].is_shared && whole.iter().filter(|other| **other == whole[at]).count() == 1;
    let command = |(at, prompt): (usize, &PromptDef)| {
        if is_alone(at) { whole[at].clone() } else { full_name(&server.part, &prompt.part) }
    };
    offer.prompts.iter().enumerate().map(command).collect()
}

fn unavailable(server: &Server, error: CallError) -> Error {
    let reason = match error {
        CallError::SignIn(_) => return Error::NeedsSignIn { server: server.entry.name.clone() },
        CallError::Cancelled => "it was interrupted".into(),
        CallError::Refused(reason) | CallError::Broken(reason) => reason,
    };
    Error::Unavailable { server: server.entry.name.clone(), reason }
}

fn prompt_arguments(prompt: &PromptDef, typed: &str) -> Result<Map<String, Value>, Error> {
    let mut values = Map::new();
    let mut rest = typed.trim();
    for (at, (name, _, required)) in prompt.arguments.iter().enumerate() {
        let is_last = at + 1 == prompt.arguments.len();
        let (value, more) = if is_last { (rest, "") } else { next_word(rest) };
        rest = more.trim_start();
        let value = value.trim();
        let value = value.strip_prefix('"').and_then(|value| value.strip_suffix('"')).unwrap_or(value);
        if !value.is_empty() {
            values.insert(name.clone(), Value::String(value.to_owned()));
        } else if *required {
            let all: Vec<String> = prompt.arguments.iter().map(|(name, _, _)| format!("<{name}>")).collect();
            return Err(Error::Invalid(format!("{name:?} is missing. Type: {}", all.join(" "))));
        }
    }
    Ok(values)
}

fn next_word(text: &str) -> (&str, &str) {
    if let Some(inside) = text.strip_prefix('"')
        && let Some(end) = inside.find('"')
    {
        return text.split_at(end + 2);
    }
    text.split_at(text.find(char::is_whitespace).unwrap_or(text.len()))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resource {
    /// What follows the `@`: `server:scheme://path`.
    pub mention: String,
    pub server: String,
    pub uri: String,
    pub title: String,
    pub description: String,
    pub media_type: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prompt {
    /// `mcp__server__prompt`, typed after a `/`.
    pub command: String,
    pub server: String,
    pub title: String,
    pub description: String,
    pub arguments: Vec<PromptArgument>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromptArgument {
    pub name: String,
    pub description: String,
    pub required: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// CC-801
    #[test]
    fn typed_words_fill_the_arguments_of_a_prompt() {
        let argument = |name: &str, required| (name.to_owned(), String::new(), required);
        let prompt = PromptDef {
            original: "p".into(),
            part: "p".into(),
            title: String::new(),
            description: String::new(),
            arguments: vec![argument("who", true), argument("what", false)],
        };
        let values =
            |typed: &str| prompt_arguments(&prompt, typed).map(|values| Value::Object(values).to_string());
        assert_eq!(values("ada fix the bug").unwrap(), r#"{"who":"ada","what":"fix the bug"}"#);
        assert_eq!(values(r#""ada l" "x""#).unwrap(), r#"{"who":"ada l","what":"x"}"#);
        assert_eq!(values("ada").unwrap(), r#"{"who":"ada"}"#);
        assert_eq!(values(" ").unwrap_err().to_string(), r#""who" is missing. Type: <who> <what>"#);
    }
}
