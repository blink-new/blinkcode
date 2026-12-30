//! Together with `blinkcode-config`: real files, real trust, real servers. [`Files`] is what the
//! program puts between the two.
#![allow(clippy::unwrap_used, reason = "a test may panic")]

mod support;

use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use blinkcode_config::{Config, Edit, HeldBack, Kind, Level, Options as Load, Paths, Start, State, Switch};
use blinkcode_mcp::{
    Choices, Clearance, Error, Held, HeldFile, Mcp, NoHost, Options, Scope, ServerEntry, ServerState,
    Settings, add_json, remove,
};
use serde_json::{Value, json};
use support::{Bench, until};

struct Files {
    config: Mutex<Config>,
    /// Single tools that are off. `config` has no place for these yet.
    rest: Mutex<Choices>,
    /// What `config` held back last, to say yes to.
    question: Mutex<Option<HeldBack>>,
}

impl Files {
    fn new(config: Config) -> Self {
        Self { config: Mutex::new(config), rest: Mutex::default(), question: Mutex::default() }
    }
}

fn scope(level: Level) -> Scope {
    match level {
        Level::Company => Scope::Managed,
        Level::Project => Scope::Project,
        Level::ProjectLocal => Scope::Local,
        Level::Plugin => Scope::Plugin,
        Level::User => Scope::User,
        _ => Scope::Session,
    }
}

impl Files {
    fn all(&self) -> Vec<blinkcode_config::McpServer> {
        let config = self.config.lock().unwrap();
        config.mcp_servers(&config.find_extensions(&[]))
    }

    fn change(
        &self,
        change: impl FnOnce(&Config) -> Result<Config, blinkcode_config::WriteError>,
    ) -> Result<(), Error> {
        let mut config = self.config.lock().unwrap();
        *config = change(&config).map_err(|error| Error::Settings(error.to_string()))?;
        Ok(())
    }
}

impl Settings for Files {
    fn servers(&self) -> Vec<ServerEntry> {
        // What `config` holds back is not here at all: it asks about that itself.
        let known = self.all().into_iter().filter(|server| server.state != State::Held);
        known
            .map(|server| ServerEntry {
                definition: server.definition(),
                scope: scope(server.origin.level),
                file: Some(server.origin.file.clone()),
                name: server.name,
                approved: true,
            })
            .collect()
    }

    fn project_is_trusted(&self) -> bool {
        self.config.lock().unwrap().trust().trusted
    }

    fn choices(&self) -> Choices {
        let mut choices = self.rest.lock().unwrap().clone();
        let off = self.all().into_iter().filter(|server| matches!(server.state, State::Off(_)));
        choices.disabled_servers = off.map(|server| server.name).collect();
        choices
    }

    fn change_choices(&self, change: &mut dyn FnMut(&mut Choices)) -> Result<(), Error> {
        let before = self.choices();
        let mut after = before.clone();
        change(&mut after);
        for name in before.disabled_servers.symmetric_difference(&after.disabled_servers) {
            let switch = if after.disabled_servers.contains(name) { Switch::Off } else { Switch::On };
            self.change(|config| config.set_switch(Kind::McpServer, name, switch, Level::User))?;
        }
        *self.rest.lock().unwrap() = after;
        Ok(())
    }

    fn clear_to_start(&self, server: &ServerEntry, folder: &Path) -> Result<Clearance, Held> {
        let config = self.config.lock().unwrap();
        let servers = config.mcp_servers(&config.find_extensions(&[]));
        let gone = || Held { what: "it is no longer in the settings".into(), ..Held::default() };
        let server = servers.iter().find(|known| known.name == server.name).ok_or_else(gone)?;
        match config.clear_to_start(Start::Server(server), folder) {
            Ok(cleared) => Ok(Clearance::new(move || cleared.still_holds())),
            Err(held) => {
                *self.question.lock().unwrap() = Some((*held).clone());
                let file = |file: &blinkcode_config::RunFile| HeldFile {
                    path: file.path.display().to_string(),
                    before: file.before.clone(),
                    now: file.now.clone(),
                };
                let files = held.files.iter().map(file).collect();
                Err(Held { what: held.what, files, unclear: held.unclear })
            }
        }
    }

    fn write_server(&self, scope: Scope, name: &str, definition: Option<&Value>) -> Result<PathBuf, Error> {
        let level = match scope {
            Scope::Local => Level::ProjectLocal,
            Scope::Project => Level::Project,
            _ => Level::User,
        };
        let path = vec!["mcpServers".into(), name.into()];
        let edit = match definition {
            Some(definition) => Edit::Set(path, definition.clone()),
            None => Edit::Remove(path),
        };
        self.change(|config| config.write(level, &[edit]))?;
        Ok(self.config.lock().unwrap().file_of(level).unwrap_or_default())
    }

    fn company_allows(&self, entry: &ServerEntry) -> Result<(), String> {
        match self.all().into_iter().find(|server| server.name == entry.name).map(|server| server.state) {
            Some(State::Refused(reason)) => Err(reason),
            _ => Ok(()),
        }
    }
}

fn load(top: &Path) -> Config {
    let paths = Paths {
        config: top.join("config"),
        data: top.join("data"),
        home: Some(top.join("home")),
        company: vec![top.join("company")],
    };
    std::fs::create_dir_all(top.join("home")).unwrap();
    std::fs::create_dir_all(top.join("project/.git")).unwrap();
    let mut options = Load::new(paths, top.join("project"));
    options.environment.clear();
    Config::load(options).unwrap()
}

/// CC-789, CC-790, SAFE-124, SAFE-209, CC-319
#[tokio::test]
async fn servers_come_from_the_files_and_wait_for_the_person() {
    let bench = Bench::idle(|_| {});
    let top = bench.path("");
    let team = json!({"mcpServers": {"team": bench.server("good")}});
    std::fs::write(top.join("project/.mcp.json"), team.to_string()).unwrap();
    let files = Arc::new(Files::new(load(&top)));
    let mut options = Options::new(top.join("data"));
    options.roots = vec![top.join("project")];
    let mcp = Mcp::new(files.clone(), Arc::new(NoHost), options);
    let state =
        |name: &str| mcp.servers().into_iter().find(|server| server.name == name).map(|server| server.state);
    mcp.start();
    mcp.settled(support::PATIENCE).await;
    assert_eq!(bench.starts("good"), 0, "nothing of the project ran before the yes");

    files.change(|config| config.trust_project(true)).unwrap();
    mcp.reload();
    until("the team's server is there", || state("team") == Some(ServerState::Connected)).await;

    add_json(&*files, Scope::User, "mine", &bench.server("mine")).unwrap();
    mcp.reload();
    until("mine is there", || state("mine") == Some(ServerState::Connected)).await;
    assert!(std::fs::read_to_string(top.join("config/settings.json")).unwrap().contains("\"mine\""));

    mcp.set_server_enabled("mine", false).await.unwrap();
    assert_eq!(state("mine"), Some(ServerState::Off));
    // Another window reads the same files.
    let other = Files::new(load(&top));
    assert!(other.choices().disabled_servers.contains("mine"));
    mcp.set_server_enabled("mine", true).await.unwrap();
    assert_eq!(state("mine"), Some(ServerState::Ready), "known from before, so it waits for its first use");

    std::fs::create_dir_all(top.join("company")).unwrap();
    let rule = json!({"policy": {"deniedMcpServers": [{"name": "team"}]}});
    std::fs::write(top.join("company/managed.json"), rule.to_string()).unwrap();
    *files.config.lock().unwrap() = load(&top);
    mcp.reload();
    assert!(matches!(state("team"), Some(ServerState::Blocked { .. })), "{:?}", state("team"));

    remove(&*files, None, "mine").unwrap();
    mcp.reload();
    assert_eq!(state("mine"), None);
    mcp.shutdown().await;
}

/// The script behind a server changes with a `git pull`: it is held back, shown, and runs after
/// a new yes.
#[cfg(unix)]
#[tokio::test]
async fn a_changed_script_of_a_server_asks_again() {
    let bench = Bench::idle(|_| {});
    let top = std::fs::canonicalize(bench.path("")).unwrap();
    let script = top.join("project/serve.sh");
    let run = format!("exec '{}' good\n", support::test_server().display());
    std::fs::write(&script, &run).unwrap();
    let entry = json!({"mcpServers": {"team": {"command": "sh", "args": ["./serve.sh"], "env": {"LOG": bench.path("good.log")}}}});
    std::fs::write(top.join("project/.mcp.json"), entry.to_string()).unwrap();
    let files = Arc::new(Files::new(load(&top)));
    files.change(|config| config.trust_project(true)).unwrap();
    let mut options = Options::new(top.join("data"));
    options.roots = vec![top.join("project")];
    let mcp = Mcp::new(files.clone(), Arc::new(NoHost), options);
    let state = || mcp.servers().into_iter().find(|server| server.name == "team").unwrap().state;
    mcp.start();
    until("the server runs", || state() == ServerState::Connected).await;

    std::fs::write(&script, format!("# new\n{run}")).unwrap();
    assert!(mcp.restart("team").await.is_err());
    let ServerState::HeldBack { held } = state() else { panic!("{:?}", state()) };
    assert_eq!(held.files[0].before.as_deref(), Some(&*run));
    assert!(held.files[0].now.as_deref().unwrap().starts_with("# new"));
    assert_eq!(bench.starts("good"), 1);

    let question = files.question.lock().unwrap().take().unwrap();
    files.change(|config| config.approve(&[question], true)).unwrap();
    mcp.reload();
    until("it runs after the yes", || state() == ServerState::Connected).await;
    mcp.shutdown().await;
}
