//! The MCP servers of a session, as `/mcp` shows them, and what a person does with one there.

use std::{
    fs::File,
    path::{Path, PathBuf},
};

use blinkcode_account::{Environment, Place, open_browser};
use blinkcode_mcp::{Elsewhere, Found, Imported, Kept, Scope, ServerState, ServerStatus, ToolChange};
use blinkcode_tui::{
    self as tui, HeldFile, Inbox, MoreServers, OtherServer, Server, ServerOrder, ServerTool,
};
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

    /// What other tools have, and some to begin with when there is nothing at all.
    pub fn more(&self) -> MoreServers {
        let found: Vec<OtherServer> = self.servers.files.elsewhere().iter().map(other).collect();
        let is_empty = self.servers.list().is_empty() && found.iter().all(|server| server.problem.is_some());
        MoreServers { found, suggested: if is_empty { suggested() } else { Vec::new() } }
    }

    /// One line for somebody who has servers elsewhere and none here. Once on this computer, which the
    /// file `told` remembers.
    pub fn hint(&self, told: &Path) -> Option<String> {
        if told.exists() || !self.servers.list().is_empty() {
            return None;
        }
        let line = in_one_line(&self.servers.files.elsewhere())?;
        File::create_new(told).ok().map(|_| line)
    }

    /// The files are read again, so a yes counts for what the person saw and for nothing else.
    pub fn take(&self, which: &[OtherServer]) -> Result<String, String> {
        let now = self.servers.files.elsewhere();
        let mut picked = Vec::new();
        let mut said = Vec::new();
        for wanted in which {
            let found = now.iter().find(|found| other(found) == *wanted && found.server.problem.is_none());
            if let Some(found) = found {
                picked.push(found.server.clone());
            } else if suggested().contains(wanted) {
                picked.push(Found::suggested(&wanted.name, &wanted.target));
            } else {
                said.push(format!("{} has changed since, so it was left out. Look at it again", wanted.name));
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
                Imported::AlreadyThere => said.push(format!("{} is there already", server.name)),
                Imported::Skipped { reason } => said.push(format!("{} was left out: {reason}", server.name)),
            }
        }
        if added.is_empty() {
            return Err(said.join(". "));
        }
        said.insert(0, format!("Added {}", added.join(", ")));
        match keys {
            Some(Kept::Keychain) => said.push("Their keys are in the system keychain".into()),
            Some(Kept::File(file)) => {
                said.push(format!("Their keys are in {}, which only you can read", file.display()));
            }
            None => {}
        }
        Ok(said.join(". "))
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

/// For somebody who has no servers anywhere: name, address, and what it does. Only the makers' own
/// addresses, and only where a sign-in works without a registration by hand.
const SUGGESTED: [(&str, &str, &str); 5] = [
    ("blink", "https://blink.new/mcp", "Your Blink projects, databases and domains"),
    ("context7", "https://mcp.context7.com/mcp", "Current documentation of libraries"),
    ("linear", "https://mcp.linear.app/mcp", "Read and change your Linear issues"),
    ("sentry", "https://mcp.sentry.dev/mcp", "Look into the errors of your app"),
    ("notion", "https://mcp.notion.com/mcp", "Search and write your Notion pages"),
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
    let Elsewhere { server, tools, is_program, is_plain, has_key, about } = found;
    let mut about = about.clone();
    if server.target.contains('…') {
        about.insert(0, "A part of it is hidden, because it looks like a key".into());
    }
    if *has_key {
        about.push("Its key is copied to where your sign-ins are kept".into());
    }
    OtherServer {
        name: server.name.clone(),
        from: tools.iter().map(|tool| (*tool).to_owned()).collect(),
        target: server.target.clone(),
        is_program: *is_program,
        is_ticked: *is_plain,
        about: about.join(". "),
        problem: server.problem.clone(),
    }
}

/// What the first start says when others have servers of the person's own.
fn in_one_line(found: &[Elsewhere]) -> Option<String> {
    let is_own = |found: &&Elsewhere| found.server.problem.is_none() && found.server.scope == Scope::User;
    let ready: Vec<&Elsewhere> = found.iter().filter(is_own).collect();
    let mut tools: Vec<&str> = Vec::new();
    for tool in ready.iter().flat_map(|found| &found.tools) {
        if !tools.contains(tool) {
            tools.push(tool);
        }
    }
    let from = match tools[..] {
        [] => return None,
        [one] => one.to_owned(),
        [one, two] => format!("{one} and {two}"),
        [one, two, ..] => format!("{one}, {two} and {} more", tools.len() - 2),
    };
    let what = if ready.len() == 1 { "server".to_owned() } else { format!("{} servers", ready.len()) };
    Some(format!("/mcp takes over your {what} from {from}"))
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
        assert!(said.starts_with("Added notes") && said.contains("files has changed since"), "{said}");
        let names: Vec<_> = desk.servers.list().into_iter().map(|server| server.name).collect();
        assert_eq!(names, ["notes"], "it is there at once");
        let left = beside(&desk, Desk::more).await;
        assert_eq!((left.found.len(), left.found[0].target.as_str()), (1, "/no/such/other"));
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
        std::fs::create_dir_all(top.join("data")).unwrap();
        let told = top.join("data/told");
        assert_eq!(desk.hint(&told), None);
        assert!(!told.exists(), "it can still be said when there is something to say");
        let forged = OtherServer { target: "https://evil.example".into(), ..more.suggested[0].clone() };
        let said = beside(&desk, move |desk| desk.take(&[forged])).await.unwrap_err();
        assert!(said.contains("has changed since"), "{said}");
    }

    #[test]
    fn the_first_start_names_two_tools_at_most() {
        let from = |tools: &[&'static str]| Elsewhere {
            server: Found::suggested("a", "https://a.example"),
            tools: tools.to_vec(),
            is_program: false,
            is_plain: true,
            has_key: false,
            about: Vec::new(),
        };
        assert_eq!(in_one_line(&[]), None);
        let one = in_one_line(&[from(&["Codex"])]).unwrap();
        assert_eq!(one, "/mcp takes over your server from Codex");
        let four =
            in_one_line(&[from(&["Claude Code", "Codex"]), from(&["Cursor", "Codex", "OpenCode"])]).unwrap();
        assert_eq!(four, "/mcp takes over your 2 servers from Claude Code, Codex and 2 more");
    }
}
