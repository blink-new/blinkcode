//! MCP servers in the program: the settings they come from, and `blinkcode mcp`.

pub mod command;
mod import;
pub mod keys;
mod live;
pub mod show;
mod sign_in;

use std::{
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use blinkcode_account::{SECRET_VARIABLES, SecretPlace};
use blinkcode_config::{
    Candidate, Cleared, Config, Edit, Extensions, HeldBack, Kind, Level, McpServer, Start, State, Switch,
    WriteError,
};
use blinkcode_mcp::{
    Choices, Elsewhere, Error, Mcp, NoHost, Options, Places, Refusal, Scope, ServerEntry, Settings,
    find_elsewhere,
};
pub use live::Servers;
use serde_json::Value;

use crate::session::own_variables;

/// The servers of the settings files. `config` reads and writes them, holds back what the person
/// hasn't said yes to, and knows what the company allows.
///
/// Answers come from memory, because servers ask before every call.
pub struct ServerFiles(Mutex<Read>);

struct Read {
    config: Config,
    servers: Vec<McpServer>,
    /// What the person has to look at before one that waits may run.
    waiting: Vec<HeldBack>,
}

impl Read {
    fn new(config: Config) -> Self {
        let extensions = config.find_extensions(&[]);
        Self::of(config, &extensions)
    }

    fn of(config: Config, extensions: &Extensions) -> Self {
        let servers = config.mcp_servers(extensions);
        let held = config.held_back().iter().chain(extensions.held_back());
        let waits = |held: &&HeldBack| {
            let mut servers = servers.iter().filter(|server| server.state == State::Held);
            held.kind == "mcpServers" && servers.any(|server| server.name == held.name)
        };
        Self { waiting: held.filter(waits).cloned().collect(), servers, config }
    }
}

impl ServerFiles {
    pub fn new(config: Config) -> Arc<Self> {
        Arc::new(Self(Mutex::new(Read::new(config))))
    }

    /// For a session, which has looked for all of them already.
    pub fn found(config: Config, extensions: &Extensions) -> Arc<Self> {
        Arc::new(Self(Mutex::new(Read::of(config, extensions))))
    }

    fn read(&self) -> MutexGuard<'_, Read> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The same files, for a command about one server. The others don't start for it.
    fn only(&self, name: &str) -> Result<Arc<Self>, Error> {
        let mut read = Read::new(self.read().config.clone());
        if !read.servers.iter().any(|server| server.name == name) {
            let known = read.servers.into_iter().map(|server| server.name).collect();
            return Err(Error::UnknownServer { name: name.into(), known });
        }
        read.servers.retain(|server| server.name == name);
        read.waiting.retain(|held| held.name == name);
        Ok(Arc::new(Self(Mutex::new(read))))
    }

    fn waiting(&self) -> Vec<HeldBack> {
        self.read().waiting.clone()
    }

    /// Every entry of this name without a yes, also when another one is used in its place.
    fn held(&self, name: &str) -> Vec<HeldBack> {
        let read = self.read();
        let held = read.config.held_back().iter();
        held.filter(|held| held.kind == "mcpServers" && held.name == name).cloned().collect()
    }

    /// Each entry of this name in the settings files, strongest first.
    fn places(&self, name: &str) -> Vec<Candidate> {
        self.read().config.explain_at(&["mcpServers", name])
    }

    fn missed_by(&self, name: &str) -> Option<String> {
        let read = self.read();
        let server = read.servers.iter().find(|server| server.name == name)?;
        read.config.missed_by(server)
    }

    /// The folder a server starts in, in words. `None` for one that is an address.
    pub fn starts_in(&self, name: &str) -> Option<String> {
        let read = self.read();
        let server =
            read.servers.iter().find(|server| server.name == name && server.entry.command.is_some())?;
        Some(match (read.config.own_folder_of(server), &server.entry.cwd) {
            (Some(own), _) => format!("{} (its own folder)", own.display()),
            (None, Some(cwd)) => read.config.project().root.join(cwd).display().to_string(),
            (None, None) => read.config.project().root.display().to_string(),
        })
    }

    /// What other tools on this computer have, without what is here.
    pub fn elsewhere(&self) -> Vec<Elsewhere> {
        let here = self.servers();
        let taken: Vec<String> = self.waiting().into_iter().map(|question| question.name).collect();
        let config = self.read().config.clone();
        let Some(home) = &config.paths().home else { return Vec::new() };
        let project = config.project();
        let places = Places::new(home, Some(project.root.clone()), |name| std::env::var(name).ok());
        let places = Places { folder: Some(project.cwd.clone()), ..places };
        find_elsewhere(&places, &here, &taken, &options(&config).environment)
    }

    fn change(&self, change: impl FnOnce(&Config) -> Result<Config, WriteError>) -> Result<(), Error> {
        let mut read = self.read();
        let config = change(&read.config).map_err(|error| Error::Settings(error.to_string()))?;
        *read = Read::new(config);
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
        let servers = self.read().servers.clone();
        for server in servers {
            // Of one that waits for a yes, `config` gives the question and not the entry.
            if server.state == State::Held {
                continue;
            }
            let places = self.places(&server.name);
            let used = scope(server.origin.level);
            entries.push(ServerEntry {
                definition: server.definition(),
                scope: used,
                file: Some(server.origin.file),
                name: server.name.clone(),
                approved: true,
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

    /// `config` gives out no server of a project before the yes, so what it gives may run.
    fn project_is_trusted(&self) -> bool {
        true
    }

    fn choices(&self) -> Choices {
        let read = self.read();
        let off = read.servers.iter().filter(|server| matches!(server.state, State::Off(_)));
        Choices { disabled_servers: off.map(|server| server.name.clone()).collect(), ..Choices::default() }
    }

    fn change_choices(&self, change: &mut dyn FnMut(&mut Choices)) -> Result<(), Error> {
        let before = self.choices();
        let mut after = before.clone();
        change(&mut after);
        if after.disabled_tools != before.disabled_tools {
            let how = "Use `disabledTools` in the server settings to disable individual tools";
            return Err(Error::Settings(how.into()));
        }
        for name in before.disabled_servers.symmetric_difference(&after.disabled_servers) {
            let switch = if after.disabled_servers.contains(name) { Switch::Off } else { Switch::On };
            self.change(|config| config.set_switch(Kind::McpServer, name, switch, Level::User))?;
        }
        for name in after.approved_servers.keys() {
            if let Some(question) = self.waiting().into_iter().find(|question| question.name == *name) {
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
        let file = self.read().config.file_of(level).unwrap_or_default();
        let places = self.places(name).into_iter().map(|place| place.origin);
        let mut places = places.chain(self.held(name).into_iter().map(|held| held.origin));
        if let Some(place) = places.find(|place| place.level == level) {
            let there = place.file.display();
            if definition.is_some() {
                return Err(Error::Invalid(format!("MCP server {name:?} is already configured in {there}")));
            }
            if place.file != file {
                return Err(Error::Invalid(format!(
                    "MCP server {name:?} is configured in {there}. Remove it from that file."
                )));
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
        let read = self.read();
        match read.servers.iter().find(|server| server.name == entry.name).map(|server| &server.state) {
            Some(State::Refused(reason)) => Err(reason.clone()),
            _ => Ok(()),
        }
    }

    fn clear_to_start(&self, entry: &ServerEntry) -> Result<Cleared, Refusal> {
        let Read { config, servers, .. } = &*self.read();
        let server = servers.iter().find(|server| server.name == entry.name);
        let server = server.ok_or_else(|| "The server is no longer in the settings".to_owned())?;
        config.clear_to_start(Start::Server(server), &config.project().root)
    }
}

/// Servers of the person's own that other programs have.
pub struct Offer {
    pub count: usize,
    pub tools: Vec<&'static str>,
}

/// `None` when there are none, or when somebody has servers here already and knows the way.
pub fn elsewhere(config: &Config) -> Option<Offer> {
    let files = ServerFiles::new(config.clone());
    if !files.read().servers.is_empty() {
        return None;
    }
    let is_own = |found: &Elsewhere| found.server.problem.is_none() && found.server.scope == Scope::User;
    let found: Vec<Elsewhere> = files.elsewhere().into_iter().filter(is_own).collect();
    let mut tools: Vec<&str> = Vec::new();
    for tool in found.iter().flat_map(|found| &found.tools) {
        if !tools.contains(tool) {
            tools.push(tool);
        }
    }
    (!found.is_empty()).then_some(Offer { count: found.len(), tools })
}

impl Offer {
    pub fn counted(&self) -> String {
        if self.count == 1 { "1 MCP server".to_owned() } else { format!("{} MCP servers", self.count) }
    }

    /// For `/doctor`.
    pub fn in_words(&self) -> String {
        format!("Found {} in {}. Run `/mcp` to choose which to add.", self.counted(), names(&self.tools))
    }
}

/// Two names at most.
pub fn names(tools: &[&str]) -> String {
    match tools {
        [one, two] => format!("{one} and {two}"),
        [one, two, more @ ..] => format!("{one}, {two} and {} more", more.len()),
        few => few.concat(),
    }
}

/// What every [`Mcp`] of this program starts from: the project, the data folder, the keychain, an
/// environment without the person's Blink key, and the variables of the settings. A server runs
/// outside the sandbox, so it gets none that a file of the project sets.
pub fn options(config: &Config) -> Options {
    let mut options = Options::new(config.paths().data.clone());
    options.client = ("Blink Code".into(), env!("CARGO_PKG_VERSION").into());
    options.roots = vec![config.project().root.clone()];
    for name in SECRET_VARIABLES {
        options.environment.remove(name);
    }
    [options.variables, options.named_only] = own_variables(config);
    options.secrets = Some(SecretPlace::of_this_computer(&config.paths().data));
    options
}

/// Starts the servers, with nobody there to answer their questions.
fn start(files: &Arc<ServerFiles>) -> Servers {
    start_for(files, None)
}

/// The same for a session, which keeps their long results in a folder of its own.
pub fn start_for(files: &Arc<ServerFiles>, results: Option<PathBuf>) -> Servers {
    let options = Options { results, ..options(&files.read().config) };
    let mcp = Mcp::new(files.clone(), Arc::new(NoHost), options);
    mcp.start();
    Servers { files: Arc::clone(files), mcp }
}
