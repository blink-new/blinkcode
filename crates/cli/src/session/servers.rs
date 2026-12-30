//! The MCP servers of a session, in the form the engine asks for.

use std::{sync::Arc, time::Duration};

use blinkcode_api::Tool;
use blinkcode_config::Config;
use blinkcode_engine::{Servers, ToolSource};
use blinkcode_mcp::{Mcp, NoHost, ServerState, Settings, Toolset};
use blinkcode_protocol::{ToolContent, ToolSpec};
use serde_json::{Value, json};

use crate::servers::{ServerFiles, options};

/// How long the first request waits for them. One that is slower comes in at a later prompt.
const PATIENCE: Duration = Duration::from_secs(1);
/// Ending them takes two seconds at most. This is for when even that hangs.
const GOODBYE: Duration = Duration::from_secs(3);

pub struct SessionServers(Mcp);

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
        self.0.servers().into_iter().map(|server| (server.name, state(server.state))).collect()
    }

    /// Begins to start them and waits for none. `None` when there are none.
    pub fn start(config: &Config) -> Option<Arc<Self>> {
        let files = ServerFiles::new(config.clone());
        if files.servers().is_empty() {
            return None;
        }
        let mcp = Mcp::new(files, Arc::new(NoHost), options(config));
        mcp.start();
        Some(Arc::new(Self(mcp)))
    }
}

#[async_trait::async_trait]
impl Servers for SessionServers {
    async fn ready(&self) -> Vec<String> {
        self.0.settled(PATIENCE).await;
        let told = self.0.servers().into_iter().filter_map(|server| {
            let why = match server.state {
                ServerState::Connecting => "still starts. Its tools come in when it is there".to_owned(),
                ServerState::Failed { reason } => format!("could not be started: {reason}"),
                ServerState::Blocked { reason } => format!("is not used: {reason}"),
                ServerState::NeedsSignIn => {
                    format!("needs a sign-in. Run `blinkcode mcp login {}`", server.name)
                }
                _ => return None,
            };
            Some(format!("The MCP server {} {why}.", server.name).replace("..", "."))
        });
        told.collect()
    }

    fn for_agent(&self, context_window: u64) -> Arc<dyn ToolSource> {
        Arc::new(OfAgent(self.0.toolset(context_window)))
    }

    async fn read(&self, mention: &str) -> Option<Result<Vec<ToolContent>, String>> {
        let read = self.0.read_mention(mention).await?;
        Some(read.map_err(|error| error.to_string()))
    }

    async fn end(&self) {
        tokio::time::timeout(GOODBYE, self.0.shutdown()).await.ok();
    }
}

struct OfAgent(Toolset);

impl ToolSource for OfAgent {
    fn update(&self) -> Option<String> {
        self.0.update()
    }

    fn tools(&self) -> Vec<Arc<dyn Tool>> {
        self.0.tools()
    }

    fn find(&self, query: &str) -> Vec<ToolSpec> {
        self.0.find(query)
    }
}

/// For the first event of a run.
pub fn shown(servers: Option<&SessionServers>) -> Value {
    let list = servers.map(SessionServers::list).unwrap_or_default().into_iter();
    list.map(|(name, state)| json!({"name": name, "status": state})).collect()
}
