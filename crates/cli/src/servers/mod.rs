//! MCP servers in the program: the settings they come from, and `blinkcode mcp`.

pub mod command;
mod import;
mod show;
mod sign_in;

use std::{
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use blinkcode_account::{Keychain, SECRET_VARIABLES, SystemKeychain};
use blinkcode_config::{
    Candidate, Cleared, Config, Edit, HeldBack, Kind, Level, McpServer, Start, State, Switch, WriteError,
};
use blinkcode_mcp::{Choices, Error, Mcp, NoHost, Options, Refusal, Scope, ServerEntry, Settings, Vault};
use blinkcode_protocol::Secret;
use serde_json::Value;

/// The servers of the settings files. `config` reads and writes them, holds back what the person
/// hasn't said yes to, and knows what the company allows.
pub struct ServerFiles {
    config: Mutex<Config>,
    /// The one server a command is about. The others don't start for it.
    only: Option<String>,
}

impl ServerFiles {
    pub fn new(config: Config) -> Arc<Self> {
        Arc::new(Self { config: Mutex::new(config), only: None })
    }

    fn config(&self) -> MutexGuard<'_, Config> {
        self.config.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The same files, for a command about one server.
    fn only(&self, name: &str) -> Result<Arc<Self>, Error> {
        let known: Vec<String> = self.all().into_iter().map(|server| server.name).collect();
        if !known.iter().any(|known| known == name) {
            return Err(Error::UnknownServer { name: name.into(), known });
        }
        Ok(Arc::new(Self { config: Mutex::new(self.config().clone()), only: Some(name.into()) }))
    }

    fn all(&self) -> Vec<McpServer> {
        let config = self.config();
        let mut servers = config.mcp_servers(&config.find_extensions(&[]));
        servers.retain(|server| self.only.as_ref().is_none_or(|only| *only == server.name));
        servers
    }

    /// What the person has to look at before this server may run.
    fn question(&self, name: &str) -> Option<HeldBack> {
        let config = self.config();
        config.held_back().iter().find(|held| held.kind == "mcpServers" && held.name == name).cloned()
    }

    /// Each entry of this name in the settings files, strongest first.
    fn places(&self, name: &str) -> Vec<Candidate> {
        self.config().explain_at(&["mcpServers", name])
    }

    fn change(&self, change: impl FnOnce(&Config) -> Result<Config, WriteError>) -> Result<(), Error> {
        let mut config = self.config();
        *config = change(&config).map_err(|error| Error::Settings(error.to_string()))?;
        Ok(())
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

impl Settings for ServerFiles {
    fn servers(&self) -> Vec<ServerEntry> {
        let mut entries = Vec::new();
        for server in self.all() {
            let places = self.places(&server.name);
            let used = scope(server.origin.level);
            // Of one that waits for a yes, `config` gives only the name.
            let waits = server.state == State::Held;
            let written = places.iter().find(|place| waits && place.origin.file == server.origin.file);
            entries.push(ServerEntry {
                definition: written.map_or_else(|| server.definition(), |place| place.value.clone()),
                scope: used,
                file: Some(server.origin.file),
                name: server.name.clone(),
                approved: !waits,
            });
            // Weaker ones of the same name are not used, but can be removed.
            let weaker = places.into_iter().filter(|place| scope(place.origin.level) > used);
            entries.extend(weaker.map(|place| ServerEntry {
                name: server.name.clone(),
                scope: scope(place.origin.level),
                definition: place.value,
                file: Some(place.origin.file),
                approved: false,
            }));
        }
        entries
    }

    /// `config` asks about each server of a project, trusted or not, and says so in `approved`.
    fn project_is_trusted(&self) -> bool {
        true
    }

    fn choices(&self) -> Choices {
        let off = self.all().into_iter().filter(|server| matches!(server.state, State::Off(_)));
        Choices { disabled_servers: off.map(|server| server.name).collect(), ..Choices::default() }
    }

    fn change_choices(&self, change: &mut dyn FnMut(&mut Choices)) -> Result<(), Error> {
        let before = self.choices();
        let mut after = before.clone();
        change(&mut after);
        if after.disabled_tools != before.disabled_tools {
            let how = "single tools are switched off with `disabledTools` in the server's entry";
            return Err(Error::Settings(how.into()));
        }
        for name in before.disabled_servers.symmetric_difference(&after.disabled_servers) {
            let switch = if after.disabled_servers.contains(name) { Switch::Off } else { Switch::On };
            self.change(|config| config.set_switch(Kind::McpServer, name, switch, Level::User))?;
        }
        for name in after.approved_servers.keys() {
            if let Some(question) = self.question(name) {
                self.change(|config| config.approve(&[question], true))?;
            }
        }
        for name in after.refused_servers.keys() {
            self.change(|config| config.set_switch(Kind::McpServer, name, Switch::Off, Level::User))?;
        }
        Ok(())
    }

    fn write_server(&self, scope: Scope, name: &str, definition: Option<&Value>) -> Result<PathBuf, Error> {
        let level = match scope {
            Scope::Local => Level::ProjectLocal,
            Scope::Project => Level::Project,
            _ => Level::User,
        };
        let file = self.config().file_of(level).unwrap_or_default();
        let mut there = self.places(name).into_iter().filter(|place| place.origin.level == level);
        if let Some(place) = there.next() {
            let there = place.origin.file.display();
            if definition.is_some() {
                return Err(Error::Invalid(format!(
                    "there is already an MCP server named {name:?} in {there}"
                )));
            }
            if place.origin.file != file {
                return Err(Error::Invalid(format!("{name:?} stands in {there}. Take it out of that file")));
            }
        }
        let path = vec!["mcpServers".into(), name.into()];
        let edit = match definition {
            Some(definition) => Edit::Set(path, definition.clone()),
            None => Edit::Remove(path),
        };
        self.change(|config| config.write(level, &[edit]))?;
        Ok(file)
    }

    fn company_allows(&self, entry: &ServerEntry) -> Result<(), String> {
        match self.all().into_iter().find(|server| server.name == entry.name).map(|server| server.state) {
            Some(State::Refused(reason)) => Err(reason),
            _ => Ok(()),
        }
    }

    fn clear_to_start(&self, entry: &ServerEntry) -> Result<Cleared, Refusal> {
        let server = self.all().into_iter().find(|server| server.name == entry.name);
        let server = server.ok_or_else(|| "it is no longer in the settings".to_owned())?;
        let config = self.config();
        config.clear_to_start(Start::Server(&server), &config.project().root)
    }
}

/// The system's keychain, for the tokens of servers.
struct Tokens(SystemKeychain);

impl Vault for Tokens {
    fn read(&self, account: &str) -> Result<Option<Secret>, String> {
        self.0.read(&named(account))
    }

    fn write(&self, account: &str, secret: &Secret) -> Result<(), String> {
        self.0.write(&named(account), secret)
    }

    fn delete(&self, account: &str) -> Result<(), String> {
        self.0.delete(&named(account))
    }
}

/// Beside the keys of providers, which are saved under the provider's name.
fn named(account: &str) -> String {
    format!("mcp:{account}")
}

/// Starts the servers, with nobody there to answer their questions.
fn start(files: &Arc<ServerFiles>) -> Mcp {
    let config = files.config();
    let mut options = Options::new(config.paths().data.clone());
    options.client = ("Blink Code".into(), env!("CARGO_PKG_VERSION").into());
    options.roots = vec![config.project().root.clone()];
    for name in SECRET_VARIABLES {
        options.environment.remove(name);
    }
    options.vault = Some(Arc::new(Tokens(SystemKeychain)));
    drop(config);
    let mcp = Mcp::new(files.clone(), Arc::new(NoHost), options);
    mcp.start();
    mcp
}
