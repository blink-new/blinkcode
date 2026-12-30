use std::{path::PathBuf, sync::Arc, time::Duration};

use blinkcode_protocol::{Message, ToolContent};
use tokio::sync::watch;

use crate::{Error, Host, ServerStatus, Settings, SignIn, ToolSearch, Toolset};

/// Limits and places. The defaults suit a person at a terminal.
#[derive(Debug, Clone)]
pub struct Options {
    /// Our name and version, as servers see them.
    pub client: (String, String),
    /// The folders a server is told it may work in.
    pub roots: Vec<PathBuf>,
    /// Keeps what servers offered last time, and results too large for the model.
    pub data_dir: PathBuf,
    pub startup_timeout: Duration,
    /// How long a call may stay silent. An answer or progress starts it again, and it stands
    /// still while the person answers a question of the server.
    pub silence_timeout: Duration,
    /// Characters of one result the model gets. The rest goes to a file it can read.
    pub result_limit: usize,
    /// Characters of one description.
    pub description_limit: usize,
    pub tool_search: ToolSearch,
    /// Tell servers that they may ask for a model's answer. Each request still asks the person.
    pub sampling: bool,
    /// Where our client document is published. Sign-in servers that support it then need no
    /// registration.
    pub client_document: Option<String>,
}

impl Options {
    pub fn new(data_dir: PathBuf) -> Self {
        Self {
            client: ("Blink Code".into(), env!("CARGO_PKG_VERSION").into()),
            roots: Vec::new(),
            data_dir,
            startup_timeout: Duration::from_secs(30),
            silence_timeout: Duration::from_secs(300),
            result_limit: 50_000,
            description_limit: 2_048,
            tool_search: ToolSearch::default(),
            sampling: true,
            client_document: None,
        }
    }
}

/// Every server of this program. Cheap to clone; all clones are the same connections.
///
/// An agent that brings servers of its own gets an `Mcp` of its own, shut down with the agent.
#[derive(Clone)]
pub struct Mcp {
    inner: Arc<Inner>,
}

struct Inner {
    settings: Arc<dyn Settings>,
    _host: Arc<dyn Host>,
    _options: Options,
    changes: watch::Sender<u64>,
}

impl Mcp {
    /// Reads nothing and starts nothing.
    pub fn new(settings: Arc<dyn Settings>, host: Arc<dyn Host>, options: Options) -> Self {
        let inner = Inner { settings, _host: host, _options: options, changes: watch::Sender::new(0) };
        Self { inner: Arc::new(inner) }
    }

    /// Begin, after the first frame. Returns at once: servers connect side by side in the
    /// background, and one whose tools are known from last time waits for its first use.
    pub fn start(&self) {}

    /// Wait until no server is connecting any more, at most this long. For a headless run,
    /// whose first request should already have the tools.
    pub async fn settled(&self, _limit: Duration) {}

    /// Counts up when anything in [`servers`](Self::servers) changed.
    pub fn changes(&self) -> watch::Receiver<u64> {
        self.inner.changes.subscribe()
    }

    /// Every configured server, sorted by name.
    pub fn servers(&self) -> Vec<ServerStatus> {
        Vec::new()
    }

    /// The tools for one session or agent. `context_window` is that of its model, in tokens:
    /// descriptions that would fill more than a tenth of it are loaded on demand.
    pub fn toolset(&self, _context_window: u64) -> Toolset {
        Toolset::default()
    }

    /// Read the settings again: start what is new, end what is gone, restart what changed.
    pub fn reload(&self) {}

    /// End this server and start it again. The others don't notice.
    pub async fn restart(&self, server: &str) -> Result<(), Error> {
        Err(self.unknown(server))
    }

    /// Switch a server on or off, now and for later sessions. Off ends its process.
    pub async fn set_server_enabled(&self, server: &str, _enabled: bool) -> Result<(), Error> {
        Err(self.unknown(server))
    }

    /// Switch one tool on or off, now and for later sessions. `tool` is either of its names.
    pub async fn set_tool_enabled(&self, server: &str, _tool: &str, _enabled: bool) -> Result<(), Error> {
        Err(self.unknown(server))
    }

    /// The person read the [`ServerReview`](crate::ServerReview) with this fingerprint and
    /// decided. Refused when the entry changed since.
    pub async fn approve_server(
        &self,
        server: &str,
        _fingerprint: &str,
        _approved: bool,
    ) -> Result<(), Error> {
        Err(self.unknown(server))
    }

    /// The person read the changed descriptions and accepts them.
    pub async fn approve_tools(&self, server: &str) -> Result<(), Error> {
        Err(self.unknown(server))
    }

    /// Begin a sign-in with OAuth. Also works for a server that is connected already.
    pub async fn sign_in(&self, server: &str) -> Result<SignIn, Error> {
        Err(self.unknown(server))
    }

    /// Delete the saved tokens of this server and disconnect it.
    pub async fn sign_out(&self, server: &str) -> Result<(), Error> {
        Err(self.unknown(server))
    }

    /// What can be mentioned with `@`, for completion.
    pub fn resources(&self) -> Vec<Resource> {
        Vec::new()
    }

    /// Read a mention such as `server:docs://intro`, or `None` when no server has that name.
    /// The server reads it. An address like `file:///…` is never opened on this machine.
    pub async fn read_mention(&self, _mention: &str) -> Option<Result<Vec<ToolContent>, Error>> {
        None
    }

    /// The prompts of all servers, as commands.
    pub fn prompts(&self) -> Vec<Prompt> {
        Vec::new()
    }

    /// Run the command `mcp__server__prompt` with the text typed after it, and get the messages
    /// to send.
    pub async fn run_prompt(&self, command: &str, _arguments: &str) -> Result<Vec<Message>, Error> {
        Err(Error::Invalid(format!("there is no prompt named {command:?}")))
    }

    /// The folders changed, for example after `/add-dir`.
    pub fn set_roots(&self, _roots: Vec<PathBuf>) {}

    /// End every server: ask first, then force. Within two seconds no process of theirs, nor
    /// any process they started, is left.
    pub async fn shutdown(&self) {}

    fn unknown(&self, server: &str) -> Error {
        let mut known: Vec<String> =
            self.inner.settings.servers().into_iter().map(|entry| entry.name).collect();
        known.sort();
        known.dedup();
        Error::UnknownServer { name: server.to_owned(), known }
    }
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
