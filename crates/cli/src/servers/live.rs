//! The servers of this program as a list and the things a person can do with one. `blinkcode mcp`
//! uses it, and so can a view of the screen. Nothing here draws or prints.

use std::sync::Arc;

use blinkcode_config::{HeldBack, Kind, Level, Switch};
use blinkcode_mcp::{Error, Found, Imported, Mcp, ServerState, ServerStatus, SignIn};
use tokio::sync::watch;

use super::{ServerFiles, scope};

/// Cheap to clone; all clones are the same servers.
#[derive(Clone)]
pub struct Servers {
    pub files: Arc<ServerFiles>,
    pub mcp: Mcp,
}

impl Servers {
    /// Every configured server with its state and its tools, by name. One that waits for a yes has
    /// the state [`ServerState::HeldBack`] with the question: show it, then [`approve`](Self::approve).
    pub fn list(&self) -> Vec<ServerStatus> {
        let mut servers = self.mcp.servers();
        for server in &mut servers {
            if let ServerState::Failed { reason } = &mut server.state
                && let Some(file) = self.files.missed_by(&server.name)
            {
                *reason = format!(
                    "This server starts outside the project ({reason}). Use `./{file}` or set `cwd`."
                );
            }
        }
        servers.extend(self.files.waiting().into_iter().map(waiting));
        servers.sort_by(|a, b| a.name.cmp(&b.name));
        servers
    }

    /// Counts up whenever [`list`](Self::list) may have changed.
    pub fn changes(&self) -> watch::Receiver<u64> {
        self.mcp.changes()
    }

    /// On or off, now and in later sessions. Off ends its program and takes its tools away.
    pub async fn switch(&self, name: &str, on: bool) -> Result<(), Error> {
        self.known(name)?;
        let switch = if on { Switch::On } else { Switch::Off };
        self.files.change(|config| config.set_switch(Kind::McpServer, name, switch, Level::User))?;
        self.mcp.reload();
        Ok(())
    }

    /// End it and start it again. The others don't notice.
    pub async fn restart(&self, name: &str) -> Result<(), Error> {
        self.known(name)?;
        self.mcp.restart(name).await
    }

    /// Say yes to the question of a server, for this project and from now on. It starts then.
    pub async fn approve(&self, question: &HeldBack) -> Result<(), Error> {
        self.files.change(|config| config.approve(std::slice::from_ref(question), true))?;
        self.mcp.reload();
        Ok(())
    }

    /// The person read the new descriptions of its tools and lets them in.
    pub async fn approve_tools(&self, name: &str) -> Result<(), Error> {
        self.known(name)?;
        self.mcp.approve_tools(name).await
    }

    /// Open the address it gives, or show it, and wait for [`SignIn::finish`].
    pub async fn sign_in(&self, name: &str) -> Result<SignIn, Error> {
        self.known(name)?;
        self.mcp.sign_in(name).await
    }

    /// Forget its sign-in, here and at its sign-in server.
    pub async fn sign_out(&self, name: &str) -> Result<(), Error> {
        self.known(name)?;
        self.mcp.sign_out(name).await
    }

    /// Out of the person's own settings, with its key and its sign-in. It ends at once.
    pub async fn remove(&self, name: &str) -> Result<(), Error> {
        self.known(name)?;
        let scope =
            self.mcp.servers().into_iter().find(|server| server.name == name).map(|server| server.scope);
        let keys = super::keys::keys(&self.files.read().config);
        let done = blinkcode_mcp::remove(&*self.files, &keys, scope, name).await;
        if done.is_ok() {
            // It still knows the address, until the settings are read again. No sign-in is no problem.
            self.mcp.sign_out(name).await.ok();
        }
        self.mcp.reload();
        done.map(|_| ())
    }

    /// Takes over what a person picked. They start at once.
    pub async fn import(&self, picked: &[Found]) -> Vec<Imported> {
        let keys = super::keys::keys(&self.files.read().config);
        let done = blinkcode_mcp::import(&*self.files, &keys, picked).await;
        self.mcp.reload();
        done
    }

    fn known(&self, name: &str) -> Result<(), Error> {
        let known: Vec<String> = self.list().into_iter().map(|server| server.name).collect();
        if known.iter().any(|known| known == name) {
            return Ok(());
        }
        Err(Error::UnknownServer { name: name.into(), known })
    }
}

fn waiting(question: HeldBack) -> ServerStatus {
    ServerStatus {
        name: question.name.clone(),
        scope: scope(question.origin.level),
        transport: String::new(),
        target: question.what.clone(),
        state: ServerState::HeldBack { question: Box::new(question) },
        tools: Vec::new(),
        skipped_tools: Vec::new(),
        changed_tools: Vec::new(),
        resources: 0,
        prompts: 0,
        left_out: Vec::new(),
        last_output: Vec::new(),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "a test may panic")]
mod tests {
    use std::{path::Path, time::Duration};

    use blinkcode_config::{Config, Options, Paths};
    use serde_json::json;
    use tempfile::TempDir;

    use super::{super::start, *};

    /// The program opened in this folder.
    fn open(top: &Path) -> Servers {
        let paths = Paths {
            config: top.join("config"),
            data: top.join("data"),
            home: Some(top.join("home")),
            company: Vec::new(),
            managed: Vec::new(),
        };
        let mut options = Options::new(paths, top.join("project"));
        options.environment.clear();
        start(&ServerFiles::new(Config::load(options).unwrap()))
    }

    fn state(servers: &Servers, name: &str) -> ServerState {
        servers.list().into_iter().find(|server| server.name == name).unwrap().state
    }

    async fn becomes(servers: &Servers, name: &str, fits: impl Fn(&ServerState) -> bool) -> ServerState {
        let mut changes = servers.changes();
        let wait = async {
            loop {
                let now = state(servers, name);
                if fits(&now) {
                    return now;
                }
                changes.changed().await.unwrap();
            }
        };
        let limit = Duration::from_secs(20);
        tokio::time::timeout(limit, wait).await.unwrap_or_else(|_| panic!("{:?}", servers.list()))
    }

    fn works(state: &ServerState) -> bool {
        *state == ServerState::Connected
    }

    #[tokio::test]
    async fn a_person_can_do_everything_with_a_server() {
        let folder = TempDir::new().unwrap();
        let top = folder.path().canonicalize().unwrap();
        for name in ["home", "project/.git"] {
            std::fs::create_dir_all(top.join(name)).unwrap();
        }
        let exe = std::env::current_exe().unwrap();
        let server = format!("examples/mcp_test_server{}", std::env::consts::EXE_SUFFIX);
        let server = exe.ancestors().map(|folder| folder.join(&server)).find(|path| path.is_file()).unwrap();
        let entry = json!({"mcpServers": {"team": {"command": server, "args": ["good"], "env": {"LOG": top.join("log")}}}});
        std::fs::write(top.join("project/.mcp.json"), entry.to_string()).unwrap();
        let starts =
            || std::fs::read_to_string(top.join("log")).unwrap_or_default().matches("start ").count();

        let servers = open(&top);
        let ServerState::HeldBack { question } = state(&servers, "team") else {
            panic!("{:?}", servers.list())
        };
        assert!(question.what.contains("mcp_test_server"));
        assert_eq!(starts(), 0);
        servers.approve(&question).await.unwrap();
        becomes(&servers, "team", works).await;
        assert!(servers.list()[0].tools.iter().any(|tool| tool.name == "mcp__team__echo"));

        servers.restart("team").await.unwrap();
        assert_eq!((state(&servers, "team"), starts()), (ServerState::Connected, 2));

        servers.switch("team", false).await.unwrap();
        assert_eq!(state(&servers, "team"), ServerState::Off);
        assert!(servers.mcp.toolset(100_000).tools().is_empty());
        assert!(servers.restart("team").await.is_err(), "off is off");
        servers.mcp.shutdown().await;
        // The next session.
        let servers = open(&top);
        assert_eq!(state(&servers, "team"), ServerState::Off);
        servers.switch("team", true).await.unwrap();
        servers.restart("team").await.unwrap();
        becomes(&servers, "team", works).await;

        let unknown = servers.restart("tem").await.unwrap_err().to_string();
        assert!(unknown.contains("Available servers: team."), "{unknown}");
        assert!(servers.sign_in("team").await.unwrap_err().to_string().contains("doesn't support sign-in"));
        servers.mcp.shutdown().await;
    }
}
