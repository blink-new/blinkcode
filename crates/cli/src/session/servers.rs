//! The MCP servers of a session, in the form the engine asks for.

use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use blinkcode_api::Tool;
use blinkcode_config::{Behavior, Config, Extensions};
use blinkcode_engine::{MayUse, ModelInfo, ToolSource};
use blinkcode_mcp::{Scope, ServerState, ServerStatus, Toolset};
use blinkcode_permissions::RuleSet;
use blinkcode_protocol::{McpName, ToolContent};
use serde_json::{Value, json};

use super::{Draft, Ground, Live, notes};
use crate::servers::{self, ServerFiles, Servers};

pub fn add(ground: &Ground<'_>, draft: &mut Draft) {
    if ground.cli.bare {
        return;
    }
    let results = ground.outputs.join("servers");
    let servers =
        SessionServers::start(&ground.config, &ground.found, results, ground.attended, &ground.live);
    if let Some(servers) = servers {
        say_misspelled(ground, &servers);
        draft.handles.servers = Some(servers.servers.clone());
        draft.start["mcp_servers"] = shown(&servers);
        draft.parts.servers = Some(servers);
    }
}

/// A refusal for `githb` protects nobody from `github`, and nobody notices.
fn say_misspelled(ground: &Ground<'_>, servers: &SessionServers) {
    let name = |server: ServerStatus| {
        let of_plugin = server.scope == Scope::Plugin;
        McpName { of_plugin, ..McpName::new(server.name, "") }
    };
    let servers: Vec<McpName> = servers.servers.list().into_iter().map(name).collect();
    for (rule, meant) in RuleSet::from_config(&ground.config).for_misspelled_servers(&servers) {
        let does = if rule.behavior == Behavior::Deny { "refuses" } else { "asks about" };
        ground.notes.speak_up(format!(
            "{}: There is no MCP server of that name, so `{}` {does} nothing. Did you mean `{meant}`?",
            rule.origin, rule.text
        ));
    }
}

/// How long the first request waits for them. The model is told which are slower, and waits for one
/// when it looks for its tools.
pub const PATIENCE: Duration = Duration::from_secs(1);
/// How long the model waits then, before it is told that it can go on waiting. `npx` and `uvx` may
/// download first.
const ASKED_FOR: Duration = Duration::from_secs(60);
/// Ending them takes two seconds at most. This is for when even that hangs.
const GOODBYE: Duration = Duration::from_secs(3);

/// The same servers a person sees and changes in a view, so what they do there counts at the
/// next step of the model.
pub struct SessionServers {
    pub servers: Servers,
    live: Arc<Live>,
    refusals: Arc<Refusals>,
}

/// What the rules of the settings refuse as a whole. They can change while the session runs.
struct Refusals {
    live: Arc<Live>,
    read: Mutex<Option<(Arc<Config>, Arc<RuleSet>)>>,
}

impl Refusals {
    fn now(&self) -> Arc<RuleSet> {
        let config = self.live.now();
        let mut read = self.read.lock().unwrap_or_else(PoisonError::into_inner);
        match &*read {
            Some((from, rules)) if Arc::ptr_eq(from, &config) => Arc::clone(rules),
            _ => {
                let rules = Arc::new(RuleSet::from_config(&config));
                *read = Some((config, Arc::clone(&rules)));
                rules
            }
        }
    }
}

impl SessionServers {
    /// Their names, and how far each is. They only begin when a session starts.
    pub fn list(&self) -> Vec<(String, &'static str)> {
        let state = |state: ServerState| match state {
            ServerState::Off => "off",
            ServerState::Blocked { .. } => "blocked",
            ServerState::NeedsTrust => "needs_trust",
            ServerState::NeedsApproval { .. } | ServerState::HeldBack { .. } => "needs_approval",
            ServerState::NeedsSignIn => "needs_sign_in",
            ServerState::Failed { .. } => "failed",
            ServerState::Connecting => "connecting",
            _ => "connected",
        };
        self.servers.list().into_iter().map(|server| (server.name, state(server.state))).collect()
    }

    /// Begins to start them and waits for none. `None` when there are none, not even one that waits
    /// for a yes, and none that `may_get_some` lets the person add while the session runs.
    ///
    /// What is too long for the model goes into `results`, where no other session looks.
    pub fn start(
        config: &Config,
        found: &Extensions,
        results: PathBuf,
        may_get_some: bool,
        live: &Arc<Live>,
    ) -> Option<Arc<Self>> {
        let servers = servers::start_for(&ServerFiles::found(config.clone(), found), Some(results));
        (may_get_some || !servers.list().is_empty()).then(|| {
            let refusals = Arc::new(Refusals { live: Arc::clone(live), read: Mutex::default() });
            Arc::new(Self { servers, live: Arc::clone(live), refusals })
        })
    }
}

#[async_trait::async_trait]
impl blinkcode_engine::Servers for SessionServers {
    async fn ready(&self) -> Vec<String> {
        self.servers.mcp.settled(PATIENCE).await;
        // The screen shows how each is at any moment, so nothing is kept about how they were at the start.
        if self.live.has_screen() {
            return Vec::new();
        }
        let told = self.servers.mcp.servers().into_iter().filter_map(|server| {
            let why = match server.state {
                ServerState::Connecting => {
                    "is starting. Its tools will be available when it's ready".to_owned()
                }
                ServerState::Failed { reason } => format!("couldn't start: {reason}"),
                ServerState::Blocked { reason } => format!("is blocked: {reason}"),
                ServerState::NeedsSignIn => {
                    format!("requires sign-in. Run `blinkcode mcp login {}`", server.name)
                }
                _ => return None,
            };
            let end = if why.ends_with(['.', '?', '!']) { "" } else { "." };
            Some(format!("The MCP server {} {why}{end}", server.name))
        });
        told.collect()
    }

    fn for_agent(&self, model: &ModelInfo, may_use: Option<MayUse>) -> Arc<dyn ToolSource> {
        let refusals = Arc::clone(&self.refusals);
        let refused: MayUse = Arc::new(move |name, tool| refusals.now().refuses_all_of(name, tool));
        let tools = self.servers.mcp.toolset(model.context_window).of_those(may_use).without(refused);
        Arc::new(OfAgent { tools, knows_of_notes: AtomicBool::new(false) })
    }

    fn starting(&self) -> Vec<String> {
        let servers = self.servers.mcp.servers().into_iter();
        servers.filter(|server| server.state == ServerState::Connecting).map(|server| server.name).collect()
    }

    async fn read(&self, mention: &str) -> Option<Result<Vec<ToolContent>, String>> {
        let read = self.servers.mcp.read_mention(mention).await?;
        Some(read.map_err(|error| error.to_string()))
    }

    async fn end(&self) {
        tokio::time::timeout(GOODBYE, self.servers.mcp.shutdown()).await.ok();
    }
}

struct OfAgent {
    tools: Toolset,
    /// Whether the model was told where the person's own notes are.
    knows_of_notes: AtomicBool,
}

#[async_trait::async_trait]
impl ToolSource for OfAgent {
    fn update(&self) -> Option<String> {
        let told = self.tools.update();
        let notes = notes::of_the_person(&self.tools.names())
            .filter(|_| !self.knows_of_notes.swap(true, Ordering::Relaxed));
        let told: Vec<String> = told.into_iter().chain(notes).collect();
        (!told.is_empty()).then(|| told.join("\n\n"))
    }

    async fn arrive(&self) -> bool {
        self.tools.arrive(ASKED_FOR).await
    }

    fn is_starting(&self) -> bool {
        self.tools.is_starting()
    }

    fn has_any(&self) -> bool {
        self.tools.has_any()
    }

    fn tools(&self) -> Vec<Arc<dyn Tool>> {
        self.tools.tools()
    }

    fn take(&self, name: &str) -> Option<Arc<dyn Tool>> {
        self.tools.take(name)
    }

    fn forgotten(&self) {
        self.tools.forgotten();
        self.knows_of_notes.store(false, Ordering::Relaxed);
    }

    fn find(&self, query: &str) -> Vec<Arc<dyn Tool>> {
        self.tools.find(query)
    }
}

/// For the first event of a run.
fn shown(servers: &SessionServers) -> Value {
    servers.list().into_iter().map(|(name, state)| json!({"name": name, "status": state})).collect()
}
