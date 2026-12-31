//! The MCP servers of a session, as `/mcp` shows them, and what a person does with one there.

use std::path::{Path, PathBuf};

use blinkcode_account::{Environment, Place, open_browser};
use blinkcode_mcp::{Scope, ServerState, ServerStatus, ToolChange};
use blinkcode_tui::{self as tui, HeldFile, Inbox, Server, ServerOrder, ServerTool};
use similar::TextDiff;
use tokio::runtime::Handle;

use super::trust;
use crate::servers::Servers;

/// The servers, and where their work runs: the screen asks from threads of its own.
#[derive(Clone)]
pub struct Desk {
    servers: Servers,
    runtime: Handle,
}

impl Desk {
    /// Tells the screen how they are, now and whenever that changes, for as long as they live.
    /// Paths of the project are shown from its `root` on.
    pub fn open(servers: Servers, root: PathBuf, inbox: Inbox) -> Self {
        let runtime = Handle::current();
        let shown = servers.clone();
        runtime.spawn(async move {
            let mut changes = shown.changes();
            loop {
                inbox.servers(shown.list().into_iter().map(|server| view(server, &root)).collect());
                if changes.changed().await.is_err() {
                    return;
                }
            }
        });
        Self { servers, runtime }
    }

    /// Says what came of it, in both cases.
    pub fn do_this(&self, name: &str, order: ServerOrder) -> Result<String, String> {
        let done = self.runtime.block_on(async {
            match order {
                ServerOrder::Switch(on) => self.servers.switch(name, on).await?,
                ServerOrder::Restart => self.servers.restart(name).await?,
                ServerOrder::SignOut => self.servers.sign_out(name).await?,
                ServerOrder::ApproveTools => self.servers.approve_tools(name).await?,
                ServerOrder::Approve => return self.approve(name).await,
                ServerOrder::SignIn => return self.sign_in(name).await,
            }
            Ok(match order {
                ServerOrder::Switch(true) => format!("{name} is on from now on"),
                ServerOrder::Switch(false) => format!("{name} is off from now on"),
                ServerOrder::Restart => format!("{name} was started again"),
                ServerOrder::SignOut => format!("Signed out of {name}"),
                _ => format!("The new descriptions of {name} are in use"),
            })
        });
        done.map_err(|error: blinkcode_mcp::Error| format!("{name}: {error}"))
    }

    /// The question is read again here, so a yes counts for what stands there now. When that is
    /// something else than what the person saw, the settings refuse it.
    async fn approve(&self, name: &str) -> Result<String, blinkcode_mcp::Error> {
        let waiting = self.servers.list().into_iter().find(|server| server.name == name);
        match waiting.map(|server| server.state) {
            Some(ServerState::HeldBack { question }) => self.servers.approve(&question).await?,
            Some(ServerState::NeedsApproval { review }) => {
                self.servers.mcp.approve_server(name, &review.fingerprint, true).await?;
            }
            _ => return Ok(format!("{name} waits for nothing any more")),
        }
        Ok(format!("{name} is trusted from now on"))
    }

    async fn sign_in(&self, name: &str) -> Result<String, blinkcode_mcp::Error> {
        let sign_in = self.servers.sign_in(name).await?;
        let environment = Environment::of_this_process();
        let opened = Place::detect(&environment) == Place::Here
            && sign_in.url().parse().is_ok_and(|address| open_browser(&address, &environment));
        if !opened {
            return Ok(format!("No browser opens from here. In your shell: blinkcode mcp login {name}"));
        }
        sign_in.finish().await?;
        Ok(format!("Signed in to {name}"))
    }
}

fn view(status: ServerStatus, root: &Path) -> Server {
    let scope = match status.scope {
        Scope::Managed => "of the company",
        Scope::Session => "for this session",
        Scope::Local => "yours, in this project",
        Scope::Project => "of the project",
        Scope::User => "yours",
        Scope::Plugin => "of a plugin",
    };
    let state = match status.state {
        ServerState::Off => tui::ServerState::Off,
        ServerState::Blocked { reason } => tui::ServerState::Blocked(reason),
        ServerState::NeedsTrust => {
            tui::ServerState::Blocked("This project isn't trusted yet. /trust shows what it brings".into())
        }
        ServerState::NeedsApproval { review } => {
            let mut what = review.target;
            if let Some(command) = review.headers_command {
                what.push_str(&format!("\n{command}"));
            }
            let reads = review.reads_variables.join(", ");
            let unclear = Vec::from_iter(
                (!reads.is_empty()).then(|| format!("It gets these variables of yours: {reads}")),
            );
            let kind = "Server".to_owned();
            tui::ServerState::Held(Box::new(tui::Held { kind, what, unclear, ..tui::Held::default() }))
        }
        ServerState::HeldBack { question } => tui::ServerState::Held(Box::new(trust::thing(&question, root))),
        ServerState::Ready => tui::ServerState::Ready,
        ServerState::Connecting => tui::ServerState::Starting,
        ServerState::Connected => tui::ServerState::Works { is_signed_in: false },
        ServerState::NeedsSignIn => tui::ServerState::NeedsSignIn,
        ServerState::Failed { reason } => tui::ServerState::Failed(reason),
    };
    let tools = status.tools.into_iter().filter(|tool| tool.enabled);
    Server {
        name: status.name,
        scope: scope.into(),
        target: status.target,
        state,
        tools: tools.map(|tool| ServerTool { name: tool.name, description: tool.description }).collect(),
        changed_tools: status.changed_tools.into_iter().map(changed).collect(),
        skipped_tools: status.skipped_tools,
        last_output: status.last_output,
    }
}

fn changed(tool: ToolChange) -> HeldFile {
    let change = TextDiff::from_lines(&tool.before, &tool.after).unified_diff().to_string();
    HeldFile { path: tool.name, is_new: false, change: Some(change) }
}
