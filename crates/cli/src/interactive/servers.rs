//! The MCP servers of a session, as `/mcp` shows them, and what a person does with one there.

use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
};

use blinkcode_account::{Environment, Place, open_browser};
use blinkcode_mcp::{Elsewhere, Found, Imported, Kept, Scope, ServerState, ServerStatus, ToolChange};
use blinkcode_tui::{
    self as tui, HeldFile, Inbox, MoreServers, OtherServer, Server, ServerOrder, ServerTool,
};
use tokio::runtime::Handle;

use super::trust;
use crate::servers::Servers;

/// The servers, and where their work runs: the screen asks from threads of its own.
#[derive(Clone)]
pub struct Desk {
    servers: Servers,
    runtime: Handle,
    /// Removed in this session. Another tool may still have one, and it is offered again, but not chosen.
    removed: Arc<Mutex<BTreeSet<String>>>,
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
                let view = |server: ServerStatus| {
                    let folder = shown.files.starts_in(&server.name).unwrap_or_default();
                    Server { folder, ..view(server, &root) }
                };
                inbox.servers(shown.list().into_iter().map(view).collect());
                if changes.changed().await.is_err() {
                    return;
                }
            }
        });
        Self { servers, runtime, removed: Arc::default() }
    }

    /// Says what came of it, in both cases.
    pub fn do_this(&self, name: &str, order: ServerOrder) -> Result<String, String> {
        let done = self.runtime.block_on(async {
            match order {
                ServerOrder::Switch(on) => self.servers.switch(name, on).await?,
                ServerOrder::Restart => self.servers.restart(name).await?,
                ServerOrder::SignOut => self.servers.sign_out(name).await?,
                ServerOrder::ApproveTools => self.servers.approve_tools(name).await?,
                ServerOrder::Remove => {
                    self.servers.remove(name).await?;
                    self.removed.lock().unwrap_or_else(PoisonError::into_inner).insert(name.to_owned());
                }
                ServerOrder::Approve => return self.approve(name).await,
                ServerOrder::SignIn => return self.sign_in(name).await,
            }
            Ok(match order {
                ServerOrder::Switch(true) => format!("Enabled {name}"),
                ServerOrder::Switch(false) => format!("Disabled {name}"),
                ServerOrder::Restart => format!("Restarted {name}"),
                ServerOrder::SignOut => format!("Signed out of {name}"),
                ServerOrder::Remove => format!("Removed {name}"),
                _ => format!("Updated tool descriptions for {name}"),
            })
        });
        done.map_err(|error: blinkcode_mcp::Error| format!("{name}: {error}"))
    }

    /// What other tools have, and some to begin with when there is nothing at all.
    pub fn more(&self) -> MoreServers {
        let found: Vec<OtherServer> =
            self.servers.files.elsewhere().iter().map(|found| self.other(found)).collect();
        let is_empty = self.servers.list().is_empty() && found.iter().all(|server| server.problem.is_some());
        MoreServers { found, suggested: if is_empty { suggested() } else { Vec::new() } }
    }

    fn other(&self, found: &Elsewhere) -> OtherServer {
        let other = other(found);
        if !self.removed.lock().unwrap_or_else(PoisonError::into_inner).contains(&other.name) {
            return other;
        }
        let why_not = if other.why_not.is_empty() { "you removed it".into() } else { other.why_not };
        OtherServer { is_ticked: false, why_not, ..other }
    }

    /// The files are read again, so a yes counts for what the person saw and for nothing else.
    pub fn take(&self, which: &[OtherServer]) -> Result<String, String> {
        let now = self.servers.files.elsewhere();
        let mut picked = Vec::new();
        let mut said = Vec::new();
        for wanted in which {
            let found =
                now.iter().find(|found| self.other(found) == *wanted && found.server.problem.is_none());
            if let Some(found) = found {
                picked.push(found.server.clone());
            } else if suggested().contains(wanted) {
                picked.push(Found::suggested(&wanted.name, &wanted.target));
            } else {
                said.push(format!(
                    "Skipped {} because it changed during review. Review it again.",
                    wanted.name
                ));
            }
        }
        let results = self.runtime.block_on(self.servers.import(&picked));
        let mut added = Vec::new();
        let mut keys = None;
        for (server, result) in picked.iter().zip(results) {
            match result {
                Imported::Added { kept, .. } => {
                    added.push(&*server.name);
                    keys = keys.or(kept);
                }
                Imported::AlreadyThere => said.push(format!("{} is already configured", server.name)),
                Imported::Skipped { reason } => said.push(format!("Skipped {}: {reason}", server.name)),
            }
        }
        if added.is_empty() {
            return Err(sentences(&said));
        }
        let what = if added.len() > 3 { format!("{} servers", added.len()) } else { added.join(", ") };
        said.insert(0, format!("Added {what}"));
        match keys {
            Some(Kept::Keychain) => said.push("Keys are in the system keychain".into()),
            Some(Kept::File(_)) => {
                said.push("This computer has no keychain, so keys are in files only you can read".into());
            }
            None => {}
        }
        Ok(sentences(&said))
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
            _ => return Ok(format!("{name} has no pending changes")),
        }
        Ok(format!("Trusted {name}"))
    }

    async fn sign_in(&self, name: &str) -> Result<String, blinkcode_mcp::Error> {
        let sign_in = self.servers.sign_in(name).await?;
        let environment = Environment::of_this_process();
        let opened = Place::detect(&environment) == Place::Here
            && sign_in.url().parse().is_ok_and(|address| open_browser(&address, &environment));
        if !opened {
            return Ok(format!("Can't open a browser here. Run `blinkcode mcp login {name}` in your shell."));
        }
        sign_in.finish().await?;
        Ok(format!("Signed in to {name}"))
    }
}

fn sentences(lines: &[String]) -> String {
    if let [line] = lines {
        return line.clone();
    }
    let mut text = String::new();
    for line in lines {
        if !text.is_empty() {
            text.push(' ');
        }
        text.push_str(line);
        if !line.ends_with(['.', '?', '!']) {
            text.push('.');
        }
    }
    text
}

/// For somebody who has no servers anywhere: name, address, and what it does. Only the makers' own
/// addresses, and only where a sign-in works without a registration by hand.
const SUGGESTED: [(&str, &str, &str); 5] = [
    ("blink", "https://blink.new/mcp", "Your Blink projects, databases and domains"),
    ("context7", "https://mcp.context7.com/mcp", "Up-to-date library docs"),
    ("linear", "https://mcp.linear.app/mcp", "Read and update your Linear issues"),
    ("sentry", "https://mcp.sentry.dev/mcp", "Investigate errors in your app"),
    ("notion", "https://mcp.notion.com/mcp", "Search and edit your Notion pages"),
];

fn suggested() -> Vec<OtherServer> {
    let row = |(name, address, about): (&str, &str, &str)| OtherServer {
        name: name.into(),
        target: address.into(),
        about: about.into(),
        ..OtherServer::default()
    };
    SUGGESTED.into_iter().map(row).collect()
}

fn other(found: &Elsewhere) -> OtherServer {
    let Elsewhere { server, tools, is_program, is_plain, why_not, has_key, about } = found;
    let mut about = about.clone();
    if server.target.contains('…') {
        about.insert(0, "Hidden text may contain a key".into());
    }
    if *has_key {
        about.push("Adding this server copies its key and stores it with your sign-ins".into());
    }
    OtherServer {
        name: server.name.clone(),
        from: tools.iter().map(|tool| (*tool).to_owned()).collect(),
        target: server.target.clone(),
        is_program: *is_program,
        is_ticked: *is_plain,
        why_not: (*why_not).into(),
        about: sentences(&about),
        problem: server.problem.clone(),
    }
}

pub fn view(status: ServerStatus, root: &Path) -> Server {
    let scope = match status.scope {
        Scope::Managed => "company-managed",
        Scope::Session => "for this session",
        Scope::Local => "yours, in this project",
        Scope::Project => "project",
        Scope::User => "yours",
        Scope::Plugin => "plugin",
    };
    let state = match status.state {
        ServerState::Off => tui::ServerState::Off,
        ServerState::Blocked { reason } => tui::ServerState::Blocked(reason),
        ServerState::NeedsTrust => tui::ServerState::Blocked(
            "This project isn't trusted yet. Review its servers with /trust.".into(),
        ),
        ServerState::NeedsApproval { review } => {
            let mut what = review.target;
            if let Some(command) = review.headers_command {
                what.push_str(&format!("\n{command}"));
            }
            let reads = review.reads_variables.join(", ");
            let unclear = Vec::from_iter(
                (!reads.is_empty())
                    .then(|| format!("This server receives these environment variables: {reads}")),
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
        tools: tools
            .map(|tool| ServerTool {
                name: tool.original_name,
                description: tool.description,
                in_rules: tool.in_rules,
            })
            .collect(),
        changed_tools: status.changed_tools.into_iter().map(changed).collect(),
        skipped_tools: status.skipped_tools,
        last_output: status.last_output,
        folder: String::new(),
        is_leaving: false,
    }
}

fn changed(tool: ToolChange) -> HeldFile {
    let change = blinkcode_tools::compare::unified(&tool.before, &tool.after, 3, None);
    HeldFile { path: tool.name, is_new: false, change: Some(change) }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "a test may panic")]
mod tests {
    use blinkcode_config::{Config, Options, Paths};
    use serde_json::{Value, json};
    use tempfile::TempDir;

    use super::*;
    use crate::servers::{ServerFiles, start_for};

    /// The servers of somebody whose Claude Code has these.
    fn desk(top: &Path, claude: &Value) -> Desk {
        for name in ["home", "project/.git"] {
            std::fs::create_dir_all(top.join(name)).unwrap();
        }
        std::fs::write(top.join("home/.claude.json"), json!({"mcpServers": claude}).to_string()).unwrap();
        let paths = Paths {
            config: top.join("config"),
            data: top.join("data"),
            home: Some(top.join("home")),
            company: Vec::new(),
            managed: Vec::new(),
        };
        let mut options = Options::new(paths, top.join("project"));
        options.environment.clear();
        let files = ServerFiles::new(Config::load(options).unwrap());
        Desk::open(start_for(&files, None), top.join("project"), Inbox::new())
    }

    /// The screen asks from a thread of its own.
    async fn beside<T: Send + 'static>(desk: &Desk, ask: impl FnOnce(&Desk) -> T + Send + 'static) -> T {
        let desk = desk.clone();
        tokio::task::spawn_blocking(move || ask(&desk)).await.unwrap()
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_yes_takes_what_was_seen_and_nothing_else() {
        let folder = TempDir::new().unwrap();
        let top = folder.path().canonicalize().unwrap();
        let servers =
            |program: &str| json!({"files": {"command": program}, "notes": {"command": "/no/such/notes"}});
        let desk = desk(&top, &servers("/no/such/files"));
        let seen = beside(&desk, Desk::more).await;
        assert!(seen.suggested.is_empty());
        assert!(seen.found.iter().all(|server| server.is_program && !server.is_ticked), "{seen:?}");
        assert_eq!(seen.found[0].from, ["Claude Code"]);

        let changed = json!({"mcpServers": servers("/no/such/other")}).to_string();
        std::fs::write(top.join("home/.claude.json"), changed).unwrap();
        let said = beside(&desk, move |desk| desk.take(&seen.found)).await.unwrap();
        assert_eq!(said, "Added notes. Skipped files because it changed during review. Review it again.");
        let names: Vec<_> = desk.servers.list().into_iter().map(|server| server.name).collect();
        assert_eq!(names, ["notes"], "it is there at once");
        let left = beside(&desk, Desk::more).await;
        assert_eq!((left.found.len(), left.found[0].target.as_str()), (1, "/no/such/other"));
    }

    /// 4P17: it stood in the list below at once, chosen, and the next Enter there brought it back.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_removed_server_is_offered_and_not_chosen() {
        let folder = TempDir::new().unwrap();
        let top = folder.path().canonicalize().unwrap();
        let desk = desk(&top, &json!({"web": {"type": "http", "url": "https://127.0.0.1:9/mcp"}}));
        // From here on no server starts. One with an address looks for its sign-in in the keychain first.
        desk.servers.mcp.shutdown().await;
        let seen = beside(&desk, Desk::more).await.found;
        assert!(seen[0].is_ticked, "{seen:?}");
        // What `Remove` does, without its way to the keychain.
        desk.removed.lock().unwrap().insert("web".into());
        let again = beside(&desk, Desk::more).await.found;
        assert!(!again[0].is_ticked && again[0].why_not == "you removed it", "{again:?}");
        let said = beside(&desk, move |desk| desk.take(&again)).await.unwrap();
        assert_eq!(said, "Added web", "who wants it back gets it");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn somebody_without_any_gets_a_few_to_begin_with() {
        let folder = TempDir::new().unwrap();
        let top = folder.path().canonicalize().unwrap();
        let desk = desk(&top, &json!({}));
        let more = beside(&desk, Desk::more).await;
        assert!(more.found.is_empty());
        assert!(
            more.suggested.iter().all(|server| server.target.starts_with("https://") && !server.is_ticked)
        );
        let forged = OtherServer { target: "https://evil.example".into(), ..more.suggested[0].clone() };
        let said = beside(&desk, move |desk| desk.take(&[forged])).await.unwrap_err();
        assert_eq!(said, "Skipped blink because it changed during review. Review it again.");
    }
}
