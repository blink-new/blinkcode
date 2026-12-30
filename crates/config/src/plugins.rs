//! Plugins in the public format of Claude Code: a folder with `.claude-plugin/plugin.json` and
//! skills, commands, agents, hooks, MCP servers and output styles. A marketplace is a folder or
//! repository with `.claude-plugin/marketplace.json` that lists them.
//!
//! **Installing copies files and runs nothing.** Git gets no hooks and no submodules, links
//! that leave the plugin are refused, and packages or commands of a marketplace are not
//! supported. Each version has a folder of its own, so a running session keeps the one it has.
//! The commit and a hash of all files are kept, and a plugin whose files changed since is not
//! loaded.

use std::{
    collections::{BTreeMap, HashSet},
    fs::{self, File},
    io::{self, Read},
    path::{Component, Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::{
    Config, Extensions, Hook, HookGroup, Kind as Thing, Level, McpEntry, McpServer, Origin, Plugin,
    PluginPart, PluginPin, Problem, Severity, Start, State, Switch, WriteError,
    check::{Check, clean},
    files::{self, Unread},
    instructions::normal,
    jsonc::{self, Edit, Node},
    shape::Shaped,
};

/// Limits for what one plugin may bring.
const MOST_FILES: usize = 20_000;
const MOST_BYTES: u64 = 200 << 20;
const DEEPEST: usize = 24;
const GIT_TIME: Duration = Duration::from_secs(120);
/// The marketplace of plugins that were installed from a folder or repository directly.
const DIRECT: &str = "direct";

#[derive(Debug, thiserror::Error)]
pub enum PluginError {
    #[error("{0}")]
    Refused(String),
    #[error("{0}")]
    Policy(#[from] crate::Refused),
    #[error("could not change the plugins: {0}")]
    Io(#[from] io::Error),
    #[error(transparent)]
    Settings(#[from] WriteError),
}

fn refused<T>(message: impl Into<String>) -> Result<T, PluginError> {
    Err(PluginError::Refused(message.into()))
}

/// What the person knows about where plugins come from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarketplaceInfo {
    pub name: String,
    pub source: String,
    pub commit: Option<String>,
    pub auto_update: bool,
    pub plugins: Vec<Offer>,
    /// Why it can't be used.
    pub problem: Option<String>,
}

/// One plugin a marketplace offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    pub name: String,
    pub description: String,
    pub version: Option<String>,
    pub installed: bool,
}

/// A plugin that was fetched and not installed yet. Show it, ask, then [`Plugins::install`].
#[derive(Debug)]
pub struct Fetched {
    pub id: String,
    pub description: String,
    pub version: String,
    pub commit: Option<String>,
    pub sha256: String,
    pub source: String,
    /// Everything it would run once it is on: hooks and MCP servers as command lines, and what its
    /// skills may do without a question.
    pub runs: Vec<String>,
    /// Other plugins it needs, from the same marketplace.
    pub needs: Vec<String>,
    /// The company's words for this question.
    pub message: Vec<String>,
    draft: Draft,
}

/// A folder that goes away unless it is used.
#[derive(Debug)]
struct Draft(PathBuf);

impl Drop for Draft {
    fn drop(&mut self) {
        // It is in our own folder; the next clean-up takes what is left.
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Installed {
    #[serde(default)]
    plugins: Vec<Record>,
    #[serde(default)]
    marketplaces: BTreeMap<String, Known>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Record {
    id: String,
    version: String,
    #[serde(default)]
    commit: Option<String>,
    sha256: String,
    source: String,
    /// The one that counts where no project asks for another version.
    current: bool,
    #[serde(default)]
    needs: Vec<String>,
    /// Installed because another plugin needs it.
    #[serde(default)]
    by_need: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Known {
    source: String,
    #[serde(default)]
    commit: Option<String>,
    #[serde(default)]
    auto_update: bool,
}

/// Installs, updates and removes plugins. Uses Git and the disk, so call it away from the
/// screen's thread.
#[derive(Debug, Clone)]
pub struct Plugins<'a> {
    config: &'a Config,
    root: PathBuf,
}

impl Config {
    pub fn plugins(&self) -> Plugins<'_> {
        Plugins { config: self, root: self.paths().data.join("plugins") }
    }

    /// Plugins that are switched on and not installed here, with the version a project asks
    /// for. A trusted project that uses plugins offers these to the person.
    pub fn missing_plugins(&self) -> Vec<(String, Option<PluginPin>)> {
        let installed = self.plugins().read().unwrap_or_default();
        self.settings()
            .enabled
            .plugins
            .keys()
            .filter(|id| {
                *id != "*" && self.switch(Thing::Plugin, id).is_some_and(|(switch, _)| switch != Switch::Off)
            })
            .map(|id| (id.clone(), self.settings().plugin_pins.get(id).cloned()))
            .filter(|(id, pin)| {
                !installed.plugins.iter().any(|record| record.id == *id && fits(record, pin.as_ref()))
            })
            .collect()
    }

    /// Every hook that counts: of the settings, then of plugins. Equal ones run once.
    pub fn hooks(&self, extensions: &Extensions) -> Vec<Hook> {
        let company_only = self.policy().company_hooks_only();
        let own = self.policy().may_customize(crate::Customization::Hooks);
        let off = self.settings().disable_all_hooks;
        let mut hooks: Vec<Hook> = Vec::new();
        for (event, groups) in &self.settings().hooks {
            for (index, group) in groups.iter().enumerate() {
                let index = index.to_string();
                for (place, handler) in group.hooks.iter().enumerate() {
                    let place = place.to_string();
                    let origin =
                        self.origin_at(&["hooks", event, &index, "hooks", &place]).unwrap_or_default();
                    hooks.push(Hook {
                        event: event.clone(),
                        matcher: group.matcher.clone(),
                        handler: handler.clone(),
                        origin,
                        ..Hook::default()
                    });
                }
            }
        }
        hooks.retain(|hook| hook.origin.level == Level::Company || !company_only && own && !off);
        if !company_only && !off {
            hooks.extend(
                extensions
                    .plugins
                    .iter()
                    .filter(|plugin| plugin.state.is_on())
                    .flat_map(|plugin| parts_of(plugin).hooks)
                    .filter(|hook| self.clear_to_start(Start::Hook(hook), &self.project().cwd).is_ok()),
            );
        }
        let mut seen: Vec<Hook> = Vec::with_capacity(hooks.len());
        for hook in hooks {
            if !seen.iter().any(|there| {
                there.event == hook.event && there.matcher == hook.matcher && there.handler == hook.handler
            }) {
                seen.push(hook);
            }
        }
        seen
    }

    /// Every MCP server, also those that are off, refused or wait for a yes. Start only those
    /// whose state is on.
    pub fn mcp_servers(&self, extensions: &Extensions) -> Vec<McpServer> {
        let own = self.policy().may_customize(crate::Customization::Mcp);
        let mut servers: Vec<McpServer> = Vec::new();
        for (name, entry) in &self.settings().mcp_servers {
            let origin = self.origin_at(&["mcpServers", name]).unwrap_or_default();
            let state = if own || origin.level == Level::Company {
                State::On
            } else {
                State::Refused("Your company allows only its own and those of plugins.".into())
            };
            servers.push(McpServer { state, ..McpServer::new(name.clone(), entry.clone(), origin) });
        }
        for held in self.held_back().iter().filter(|held| held.kind == "mcpServers") {
            if !servers.iter().any(|server| server.name == held.name) {
                let server = McpServer::new(held.name.clone(), McpEntry::default(), held.origin.clone());
                servers.push(McpServer { state: State::Held, ..server });
            }
        }
        for plugin in extensions.plugins.iter().filter(|plugin| plugin.state.is_on()) {
            servers.extend(parts_of(plugin).servers);
        }
        for server in servers.iter_mut().filter(|server| server.state == State::On) {
            if let Err(why) = self.policy().mcp_server(server) {
                server.state = State::Refused(why.to_string());
            } else if let Some((Switch::Off, by)) = self.switch(Thing::McpServer, &server.name) {
                server.state = State::Off(by);
            } else if server.plugin.is_some()
                && self.clear_to_start(Start::Server(server), &self.project().cwd).is_err()
            {
                server.state = State::Held;
            }
        }
        servers
    }

    /// Commands of plugins, skills and agents that run files of the project nobody said yes to.
    /// Those of skills and agents are taken out here.
    pub(crate) fn hold_changed(&self, out: &mut Extensions) {
        let folder = &self.project().cwd;
        for plugin in out.plugins.iter().filter(|plugin| plugin.state.is_on()) {
            let parts = parts_of(plugin);
            let hooks = parts.hooks.iter().map(Start::Hook);
            for start in hooks.chain(parts.servers.iter().map(Start::Server)) {
                out.held.extend(self.clear_to_start(start, folder).err().map(|held| *held));
            }
        }
        let mut held = Vec::new();
        let mut keep = |start: Start<'_>| match self.clear_to_start(start, folder) {
            Ok(_) => true,
            Err(why) => {
                held.push(*why);
                false
            }
        };
        out.skills.iter_mut().for_each(|skill| skill.hooks.retain(|hook| keep(Start::Hook(hook))));
        for agent in &mut out.agents {
            agent.hooks.retain(|hook| keep(Start::Hook(hook)));
            let origin = &agent.entry.origin;
            agent.mcp_servers.retain(|name, entry| {
                let server = entry.clone().map(|entry| McpServer::new(name.clone(), entry, origin.clone()));
                server.is_none_or(|server| keep(Start::Server(&server)))
            });
        }
        out.held.append(&mut held);
        let checker = self.checker();
        let folders = [folder.clone(), self.project().root.clone()];
        for held in out.held.iter_mut().filter(|held| !held.lines.is_empty()) {
            for file in checker.complete(held, &folders) {
                out.stamps.push((file.clone(), files::Stamp::of(&file)));
            }
        }
    }

    /// The plugins, for [`Config::find_extensions`].
    pub(crate) fn load_plugins(&self, out: &mut Extensions) -> Vec<Plugin> {
        let store = self.plugins();
        let list = store.list_file();
        out.stamps.push((list.clone(), files::Stamp::of(&list)));
        let installed = store.read().unwrap_or_else(|why| {
            let origin = Origin { file: list, ..Origin::default() };
            out.problems.push(Problem {
                severity: Severity::Warning,
                origin,
                message: format!("The list of plugins can't be read: {why}"),
            });
            Installed::default()
        });
        let mut plugins: Vec<Plugin> = Vec::new();
        for folder in &self.options().plugin_folders {
            match store.in_folder(folder) {
                Ok(plugin) => plugins.push(plugin),
                Err(why) => {
                    let origin = Origin { level: Level::CommandLine, file: folder.clone(), line: 0 };
                    out.problems.push(Problem {
                        severity: Severity::Warning,
                        origin,
                        message: why.to_string(),
                    });
                }
            }
        }
        let mut ids: Vec<&str> = installed.plugins.iter().map(|record| record.id.as_str()).collect();
        ids.sort_unstable();
        ids.dedup();
        for id in ids {
            let pin = self.settings().plugin_pins.get(id);
            let Some(record) = installed.plugins.iter().find(|record| {
                record.id == id && if pin.is_some() { fits(record, pin) } else { record.current }
            }) else {
                continue;
            };
            // A folder given for this session replaces the installed one with the same name.
            if plugins.iter().any(|plugin| short(&plugin.id) == short(id)) {
                continue;
            }
            let plugin = store.plugin(record);
            if let State::Refused(why) = &plugin.state {
                let origin = Origin { level: Level::Plugin, file: plugin.folder.clone(), line: 0 };
                out.problems.push(Problem {
                    severity: Severity::Warning,
                    origin,
                    message: format!("The plugin {id} is not loaded. {why}"),
                });
            }
            plugins.push(plugin);
        }
        for plugin in plugins.iter().filter(|plugin| plugin.state.is_on()) {
            out.problems.extend(parts_of(plugin).problems);
        }
        plugins
    }
}

impl Extensions {
    /// Counts what each plugin brings, once everything was found.
    pub(crate) fn count_parts(&mut self) {
        let mut parts: BTreeMap<String, Vec<PluginPart>> = BTreeMap::new();
        let mut add = |entry: &crate::Entry, kind: Thing, tokens: usize| {
            if let Some(id) = &entry.plugin {
                let part = PluginPart { kind, name: entry.name.clone(), tokens: tokens as u64 / 4 };
                parts.entry(id.clone()).or_default().push(part);
            }
        };
        for skill in &self.skills {
            let kind = if skill.is_command { Thing::Command } else { Thing::Skill };
            let listed =
                if skill.for_model { skill.entry.description.len() + skill.entry.name.len() } else { 0 };
            add(&skill.entry, kind, listed);
        }
        self.agents.iter().for_each(|agent| {
            add(&agent.entry, Thing::Agent, agent.entry.description.len() + agent.entry.name.len())
        });
        self.styles.iter().for_each(|style| add(&style.entry, Thing::OutputStyle, 0));
        for plugin in &mut self.plugins {
            plugin.parts = parts.remove(&plugin.id).unwrap_or_default();
            if plugin.state.is_on() {
                let servers = parts_of(plugin).servers.into_iter();
                plugin.parts.extend(servers.map(|server| PluginPart {
                    kind: Thing::McpServer,
                    name: server.name,
                    tokens: 0,
                }));
            }
        }
    }
}

impl Plugins<'_> {
    /// Marketplaces the person or a trusted project added, with what they offer.
    pub fn marketplaces(&self) -> Result<Vec<MarketplaceInfo>, PluginError> {
        let installed = self.read()?;
        Ok(installed
            .marketplaces
            .iter()
            .map(|(name, known)| {
                let list = self.offers(name);
                let offer = |entry: &Listed| Offer {
                    name: entry.name.clone(),
                    description: clean(&entry.description),
                    version: entry.version.clone(),
                    installed: installed
                        .plugins
                        .iter()
                        .any(|record| record.id == format!("{}@{name}", entry.name)),
                };
                MarketplaceInfo {
                    name: name.clone(),
                    source: known.source.clone(),
                    commit: known.commit.clone(),
                    auto_update: known.auto_update,
                    plugins: list
                        .as_ref()
                        .map(|list| list.plugins.iter().map(offer).collect())
                        .unwrap_or_default(),
                    problem: list.err().map(|error| error.to_string()),
                }
            })
            .collect())
    }

    /// Adds a marketplace: `owner/repo`, `owner/repo#branch`, a Git address, or a folder. At
    /// project level it goes into the shared settings, so that others get it too.
    pub fn add_marketplace(&self, source: &str, level: Level) -> Result<(String, Config), PluginError> {
        let place = Source::read(source, &self.config.project().cwd, self.config)?;
        self.config.policy().plugin_source(&place.address())?;
        let draft = self.draft()?;
        let commit = place.fetch(&draft.0)?;
        let list = read_marketplace(&draft.0)?;
        let name = list.name.clone();
        self.change(|installed| {
            let target = self.root.join("marketplaces").join(&name);
            replace_folder(&draft.0, &target)?;
            let auto_update = installed.marketplaces.get(&name).is_some_and(|known| known.auto_update);
            installed
                .marketplaces
                .insert(name.clone(), Known { source: source.to_owned(), commit, auto_update });
            Ok(())
        })?;
        let edit = Edit::Set(vec!["marketplaces".into(), name.clone(), "source".into()], json!(source));
        Ok((name, self.config.write(level, &[edit])?))
    }

    /// Fetches the newest list of a marketplace. Installed plugins stay as they are.
    pub fn update_marketplace(&self, name: &str) -> Result<(), PluginError> {
        let Some(known) = self.read()?.marketplaces.get(name).cloned() else {
            return refused(format!("There is no marketplace `{}`.", clean(name)));
        };
        let place = Source::read(&known.source, &self.config.project().cwd, self.config)?;
        self.config.policy().plugin_source(&place.address())?;
        let draft = self.draft()?;
        let commit = place.fetch(&draft.0)?;
        if read_marketplace(&draft.0)?.name != name {
            return refused(format!(
                "The marketplace at {} has another name now. Remove `{name}` and add it again.",
                known.source
            ));
        }
        self.change(|installed| {
            replace_folder(&draft.0, &self.root.join("marketplaces").join(name))?;
            if let Some(known) = installed.marketplaces.get_mut(name) {
                known.commit = commit;
            }
            Ok(())
        })
    }

    /// Whether plugins of a marketplace are updated by themselves. The caller does it, some
    /// time after the start.
    pub fn set_auto_update(&self, name: &str, on: bool) -> Result<(), PluginError> {
        self.change(|installed| match installed.marketplaces.get_mut(name) {
            Some(known) => {
                known.auto_update = on;
                Ok(())
            }
            None => Err(io::Error::other(format!("there is no marketplace `{}`", clean(name)))),
        })
    }

    /// Forgets a marketplace. Plugins installed from it stay.
    pub fn remove_marketplace(&self, name: &str, level: Level) -> Result<Config, PluginError> {
        if !is_plain(name) {
            return refused("This is not the name of a marketplace.");
        }
        self.change(|installed| {
            installed.marketplaces.remove(name);
            match fs::remove_dir_all(self.root.join("marketplaces").join(name)) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
                _ => Ok(()),
            }
        })?;
        Ok(self.config.write(level, &[Edit::Remove(vec!["marketplaces".into(), name.into()])])?)
    }

    /// Gets a plugin and shows what it is, without installing it. `what` is `name@marketplace`,
    /// or a folder or Git address that is itself a plugin.
    pub fn fetch(&self, what: &str) -> Result<Fetched, PluginError> {
        self.fetch_pinned(what, None)
    }

    fn fetch_pinned(&self, what: &str, pin: Option<&PluginPin>) -> Result<Fetched, PluginError> {
        let named = what
            .split_once('@')
            .filter(|(name, market)| is_plain(name) && is_plain(market) && *market != DIRECT);
        let (mut place, listed, market) = match named {
            Some((name, market)) => {
                let list = self.offers(market)?;
                let Some(listed) = list.plugins.into_iter().find(|listed| listed.name == name) else {
                    return refused(format!(
                        "The marketplace {market} has no plugin `{name}`. `update` fetches its newest list."
                    ));
                };
                let known = self
                    .read()?
                    .marketplaces
                    .get(market)
                    .map(|known| known.source.clone())
                    .unwrap_or_default();
                self.config.policy().plugin_source(
                    &Source::read(&known, &self.config.project().cwd, self.config)?.address(),
                )?;
                let base = self.root.join("marketplaces").join(market);
                (Source::listed(&listed.source, &base, list.root.as_deref())?, Some(listed), market)
            }
            None => (Source::read(what, &self.config.project().cwd, self.config)?, None, DIRECT),
        };
        if let (Some(pin), Source::Git { commit, .. }) = (pin, &mut place) {
            commit.clone_from(&pin.commit);
        }
        if !matches!((&place, named), (Source::Folder(_), Some(_))) {
            self.config.policy().plugin_source(&place.address())?;
        }
        let whole = self.draft()?;
        let mut commit = place.fetch(&whole.0)?;
        let inner = place.inside(&whole.0)?;
        if let (Source::Folder(_), Some(_)) = (&place, named) {
            commit = self.read()?.marketplaces.get(market).and_then(|known| known.commit.clone());
        }
        let draft = self.draft()?;
        copy_tree(&inner, &draft.0)?;
        let manifest = read_manifest(&draft.0)?;
        let name = listed
            .as_ref()
            .map(|listed| listed.name.clone())
            .or_else(|| manifest.name.clone())
            .or_else(|| Some(inner.file_name()?.to_string_lossy().into_owned()))
            .unwrap_or_default();
        if !is_plain(&name) {
            return refused(format!(
                "`{}` can't be the name of a plugin. Letters, digits, `-`, `_` and `.` are fine.",
                clean(&name)
            ));
        }
        let id = format!("{name}@{market}");
        self.config.policy().plugin(&id)?;
        let sha256 = hash_tree(&draft.0)?;
        if pin.is_some_and(|pin| pin.sha256 != sha256) {
            return refused(format!(
                "The files of {id} are not the ones this project asks for, so it was not installed. Somebody may have changed them at their source."
            ));
        }
        let version = manifest
            .version
            .clone()
            .or_else(|| listed.as_ref().and_then(|listed| listed.version.clone()))
            .or_else(|| commit.as_ref().map(|commit| commit.chars().take(12).collect()))
            .unwrap_or_else(|| sha256.chars().take(12).collect());
        let plugin = Plugin { id: id.clone(), folder: draft.0.clone(), ..Plugin::default() };
        let parts = parts_of(&plugin);
        let mut runs: Vec<String> = parts
            .hooks
            .iter()
            .map(|hook| format!("hook {}: {}", hook.event, clean(&line_of(&hook.handler))))
            .collect();
        runs.extend(parts.servers.iter().map(|server| {
            let line =
                server.entry.command.iter().chain(&server.entry.args).cloned().collect::<Vec<_>>().join(" ");
            format!("MCP server {}: {}", server.name, clean(server.entry.url.as_deref().unwrap_or(&line)))
        }));
        // On for this look only, whatever the switches say about a plugin with this name.
        let bare =
            Plugin { id: "new@new".into(), folder: draft.0.clone(), state: State::On, ..Plugin::default() };
        for skill in
            self.config.extensions_of(bare).skills.iter().filter(|skill| !skill.allowed_tools.is_empty())
        {
            let own = skill.entry.name.trim_start_matches("new:");
            runs.push(format!("skill {own} without a question: {}", clean(&skill.allowed_tools.join(", "))));
        }
        let needs = manifest.needs(market);
        let description = manifest
            .description
            .clone()
            .or_else(|| listed.map(|listed| listed.description))
            .unwrap_or_default();
        let message = self
            .config
            .policy()
            .sources()
            .iter()
            .filter_map(|source| source.policy.plugin_message.clone())
            .collect();
        Ok(Fetched {
            id,
            description: clean(&description),
            version,
            commit,
            sha256,
            source: place.address(),
            runs,
            needs,
            message,
            draft,
        })
    }

    /// Installs what was fetched, and what it needs, and switches it on at this level. At
    /// project level the exact version is written down, so that everybody gets the same files.
    pub fn install(&self, fetched: Fetched, level: Level) -> Result<Config, PluginError> {
        let mut edits = self.put_with_needs(fetched, level, &mut HashSet::new(), false)?;
        edits.dedup();
        Ok(self.config.write(level, &edits)?)
    }

    fn put_with_needs(
        &self,
        fetched: Fetched,
        level: Level,
        seen: &mut HashSet<String>,
        by_need: bool,
    ) -> Result<Vec<Edit>, PluginError> {
        if !seen.insert(fetched.id.clone()) {
            return Ok(Vec::new());
        }
        let mut edits = Vec::new();
        for need in &fetched.needs {
            if !self.read()?.plugins.iter().any(|record| record.id == *need && record.current) {
                let more = self
                    .fetch(need)
                    .map_err(|why| PluginError::Refused(format!("{} needs {need}: {why}", fetched.id)))?;
                edits.extend(self.put_with_needs(more, level, seen, true)?);
            }
        }
        edits.push(Edit::Set(vec!["enabled".into(), "plugins".into(), fetched.id.clone()], json!(true)));
        if level == Level::Project {
            let mut pin = json!({ "sha256": fetched.sha256 });
            if let Some(commit) = &fetched.commit {
                pin["commit"] = json!(commit);
            }
            edits.push(Edit::Set(vec!["pluginPins".into(), fetched.id.clone()], pin));
        }
        self.put(&fetched, by_need)?;
        Ok(edits)
    }

    fn put(&self, fetched: &Fetched, by_need: bool) -> Result<(), PluginError> {
        self.change(|installed| {
            let record = Record {
                id: fetched.id.clone(),
                version: fetched.version.clone(),
                commit: fetched.commit.clone(),
                sha256: fetched.sha256.clone(),
                source: fetched.source.clone(),
                current: true,
                needs: fetched.needs.clone(),
                by_need: by_need
                    && !installed.plugins.iter().any(|there| there.id == fetched.id && !there.by_need),
            };
            let folder = self.folder(&record);
            if !(folder.exists() && hash_tree(&folder).is_ok_and(|hash| hash == record.sha256)) {
                replace_folder(&fetched.draft.0, &folder)?;
            }
            installed.plugins.retain(|there| !(there.id == record.id && there.sha256 == record.sha256));
            installed
                .plugins
                .iter_mut()
                .filter(|there| there.id == record.id)
                .for_each(|there| there.current = false);
            installed.plugins.push(record);
            Ok(())
        })
    }

    /// Installs the version a trusted project asks for. Refuses other files than those.
    pub fn install_missing(&self, id: &str, pin: Option<&PluginPin>) -> Result<(), PluginError> {
        let market = id.split_once('@').map(|(_, market)| market).unwrap_or_default();
        if !self.read()?.marketplaces.contains_key(market)
            && let Some(source) = self
                .config
                .settings()
                .marketplaces
                .get(market)
                .and_then(|entry| address_of(entry.source.as_ref()?))
        {
            let place = Source::read(&source, &self.config.project().root, self.config)?;
            self.config.policy().plugin_source(&place.address())?;
            let draft = self.draft()?;
            let commit = place.fetch(&draft.0)?;
            if read_marketplace(&draft.0)?.name != market {
                return refused(format!("The marketplace at {source} is not called {market}."));
            }
            self.change(|installed| {
                replace_folder(&draft.0, &self.root.join("marketplaces").join(market))?;
                installed
                    .marketplaces
                    .insert(market.to_owned(), Known { source, commit, auto_update: false });
                Ok(())
            })?;
        }
        let fetched = self.fetch_pinned(id, pin)?;
        self.put_with_needs(fetched, Level::User, &mut HashSet::new(), false)?;
        Ok(())
    }

    /// Fetches the newest version. `None` when it is the one installed. Show it and ask, then
    /// [`Plugins::install`]. The old version stays until that worked and nobody uses it.
    pub fn update(&self, id: &str) -> Result<Option<Fetched>, PluginError> {
        let installed = self.read()?;
        let Some(record) = installed.plugins.iter().find(|record| record.id == id && record.current) else {
            return refused(format!("The plugin `{}` is not installed.", clean(id)));
        };
        let what = if id.ends_with(&format!("@{DIRECT}")) {
            record.source.clone()
        } else {
            self.update_marketplace(id.split_once('@').map(|(_, market)| market).unwrap_or_default())?;
            id.to_owned()
        };
        let fetched = self.fetch(&what)?;
        Ok((fetched.sha256 != record.sha256).then_some(fetched))
    }

    /// Removes a plugin at a level. Its files go once no level and no session uses them.
    /// `forget_data` also deletes what it saved.
    pub fn remove(&self, id: &str, level: Level, forget_data: bool) -> Result<Config, PluginError> {
        let edits = ["enabled.plugins", "pluginPins"]
            .map(|path| Edit::Remove(path.split('.').map(str::to_owned).chain([id.to_owned()]).collect()));
        let config = self.config.write(level, &edits)?;
        if config
            .switch(Thing::Plugin, id)
            .is_none_or(|(_, by)| self.config.switch(Thing::Plugin, "*").is_some_and(|(_, star)| star == by))
        {
            self.change(|installed| {
                installed.plugins.retain(|record| record.id != id);
                Ok(())
            })?;
            if forget_data && let Some(folder) = self.data_folder(id).filter(|folder| folder.exists()) {
                fs::remove_dir_all(folder)?;
            }
        }
        self.clean_up()?;
        Ok(config)
    }

    /// Plugins that were installed because another needed them, and are not needed any more.
    pub fn unneeded(&self) -> Result<Vec<String>, PluginError> {
        let installed = self.read()?;
        let needed: HashSet<&String> = installed.plugins.iter().flat_map(|record| &record.needs).collect();
        Ok(installed
            .plugins
            .iter()
            .filter(|record| record.by_need && record.current && !needed.contains(&record.id))
            .map(|record| record.id.clone())
            .collect())
    }

    /// Keeps the versions a session has loaded, until the result is dropped. Hold it as long as
    /// the session lives.
    pub fn hold(&self, extensions: &Extensions) -> io::Result<Vec<File>> {
        let on = extensions
            .plugins
            .iter()
            .filter(|plugin| plugin.state.is_on() && plugin.folder.starts_with(&self.root));
        on.map(|plugin| {
            let file = self.lock_file(&plugin.folder)?;
            file.lock_shared()?;
            Ok(file)
        })
        .collect()
    }

    /// Deletes old versions nobody uses. The one before the current stays, for a project that
    /// asks for it and for going back.
    pub fn clean_up(&self) -> Result<(), PluginError> {
        self.change(|installed| {
            let mut kept: Vec<Record> = Vec::new();
            // The newest stands last.
            for record in std::mem::take(&mut installed.plugins).into_iter().rev() {
                let newer = kept.iter().filter(|there| there.id == record.id).count();
                if record.current || newer < 2 || !self.delete_unused(&self.folder(&record))? {
                    kept.push(record);
                }
            }
            kept.reverse();
            let used: HashSet<PathBuf> = kept.iter().map(|record| self.folder(record)).collect();
            for folder in versions_in(&self.root.join("cache")) {
                if !used.contains(&folder) {
                    self.delete_unused(&folder)?;
                }
            }
            installed.plugins = kept;
            Ok(())
        })
    }

    /// False when a running session holds this version.
    fn delete_unused(&self, folder: &Path) -> io::Result<bool> {
        let lock = self.lock_file(folder)?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(fs::TryLockError::WouldBlock) => return Ok(false),
            Err(fs::TryLockError::Error(error)) => return Err(error),
        }
        match fs::remove_dir_all(folder) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(true),
        }
    }

    /// Checks a folder as `plugin validate` does. Empty when all is well.
    pub fn validate(&self, folder: &Path) -> Vec<Problem> {
        let wrong = |message: String| Problem {
            severity: Severity::Warning,
            origin: Origin { file: folder.into(), ..Origin::default() },
            message,
        };
        if folder.join(MARKETPLACE).is_file() && !folder.join(MANIFEST).is_file() {
            return read_marketplace(folder).err().map(|why| wrong(why.to_string())).into_iter().collect();
        }
        match self.in_folder(folder) {
            Err(why) => vec![wrong(why.to_string())],
            Ok(plugin) => {
                let mut options = self.config.options().clone();
                options.plugin_folders = vec![folder.into()];
                let mut problems = parts_of(&plugin).problems;
                match Config::load(options) {
                    Ok(config) => {
                        let found = config.find_extensions(&[]);
                        let own = found
                            .problems
                            .into_iter()
                            .filter(|problem| problem.origin.file.starts_with(&plugin.folder));
                        problems
                            .extend(own.filter(|problem| !problems.contains(problem)).collect::<Vec<_>>());
                    }
                    Err(why) => problems.push(wrong(why.to_string())),
                }
                problems
            }
        }
    }

    fn list_file(&self) -> PathBuf {
        self.root.join("installed.json")
    }

    fn read(&self) -> io::Result<Installed> {
        match files::read(&self.list_file(), 16 << 20) {
            Ok(content) => Ok(serde_json::from_slice(&content.bytes)?),
            Err(Unread::Missing) => Ok(Installed::default()),
            Err(Unread::Unusable(why)) => Err(io::Error::other(why)),
        }
    }

    fn change(&self, work: impl FnOnce(&mut Installed) -> io::Result<()>) -> Result<(), PluginError> {
        files::locked(&self.config.paths().data, &self.list_file(), || {
            let mut installed = self.read()?;
            let before = serde_json::to_vec_pretty(&installed)?;
            work(&mut installed)?;
            let after = serde_json::to_vec_pretty(&installed)?;
            if after != before { files::write(&self.list_file(), &after) } else { Ok(()) }
        })?;
        Ok(())
    }

    fn draft(&self) -> io::Result<Draft> {
        use std::sync::atomic::{AtomicU64, Ordering};
        static COUNT: AtomicU64 = AtomicU64::new(0);
        let folder = self.root.join("drafts").join(format!(
            "{}-{}",
            std::process::id(),
            COUNT.fetch_add(1, Ordering::Relaxed)
        ));
        if folder.exists() {
            fs::remove_dir_all(&folder)?;
        }
        fs::create_dir_all(&folder)?;
        Ok(Draft(folder))
    }

    /// `cache/<marketplace>/<name>/<version>-<hash>`: a folder is never written to twice.
    fn folder(&self, record: &Record) -> PathBuf {
        let (name, market) = record.id.split_once('@').unwrap_or((&record.id, DIRECT));
        let version: String = record
            .version
            .chars()
            .map(|letter| if letter.is_ascii_alphanumeric() || letter == '.' { letter } else { '-' })
            .take(40)
            .collect();
        self.root.join("cache").join(market).join(name).join(format!(
            "{}-{}",
            version.trim_start_matches('.'),
            record.sha256.get(..12).unwrap_or("x")
        ))
    }

    fn data_folder(&self, id: &str) -> Option<PathBuf> {
        let (name, market) = id.split_once('@')?;
        (is_plain(name) && is_plain(market)).then(|| self.root.join("data").join(format!("{name}-{market}")))
    }

    fn lock_file(&self, folder: &Path) -> io::Result<File> {
        let locks = self.config.paths().data.join("locks");
        fs::create_dir_all(&locks)?;
        let name = folder.strip_prefix(&self.root).unwrap_or(folder).to_string_lossy().replace('\\', "/");
        File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(locks.join(format!("plugin-{}.lock", &files::hash(name.as_bytes())[..16])))
    }

    fn offers(&self, market: &str) -> Result<Listing, PluginError> {
        if !is_plain(market) || !self.read()?.marketplaces.contains_key(market) {
            return refused(format!("There is no marketplace `{}`. Add it first.", clean(market)));
        }
        read_marketplace(&self.root.join("marketplaces").join(market))
    }

    /// The plugin of a record, checked against its hash and the company's rules.
    fn plugin(&self, record: &Record) -> Plugin {
        let folder = self.folder(record);
        let mut plugin = Plugin {
            id: record.id.clone(),
            version: record.version.clone(),
            commit: record.commit.clone(),
            sha256: record.sha256.clone(),
            source: record.source.clone(),
            data: self.data_folder(&record.id).unwrap_or_default(),
            state: State::Off(Origin::default()),
            folder,
            ..Plugin::default()
        };
        if let Ok(manifest) = read_manifest(&plugin.folder) {
            plugin.description = clean(&manifest.description.unwrap_or_default());
            plugin.user_config = manifest.user_config;
        }
        let policy = self.config.policy();
        if let Err(why) = policy.plugin(&record.id).and_then(|()| policy.plugin_source(&record.source)) {
            plugin.state = State::Refused(format!("{why}."));
            return plugin;
        }
        if let Some((switch, by)) = self.config.switch(Thing::Plugin, &record.id) {
            plugin.origin = by.clone();
            plugin.state = if switch == Switch::Off { State::Off(by) } else { State::On };
        }
        if plugin.state.is_on() {
            match hashes_of(&plugin.folder) {
                Ok((hash, single)) if hash == record.sha256 => plugin.hashes = single.into(),
                Ok(_) => {
                    plugin.state =
                        State::Refused("Its files changed since it was installed. Install it again.".into())
                }
                Err(why) => {
                    plugin.state =
                        State::Refused(format!("Its files can't be read: {why}. Install it again."))
                }
            }
        }
        plugin
    }

    /// A folder used as a plugin without installing it.
    fn in_folder(&self, folder: &Path) -> Result<Plugin, PluginError> {
        let folder = files::canonical(&self.config.project().cwd.join(folder))?;
        let manifest = read_manifest(&folder)?;
        let name = manifest
            .name
            .clone()
            .unwrap_or_else(|| folder.file_name().unwrap_or_default().to_string_lossy().into_owned());
        if !is_plain(&name) {
            return refused(format!("`{}` can't be the name of a plugin.", clean(&name)));
        }
        let id = format!("{name}@folder");
        self.config.policy().plugin(&id)?;
        self.config.policy().plugin_source(&folder.to_string_lossy())?;
        if self.config.policy().no_command_line_extensions() {
            return refused("Your company doesn't allow plugins from the command line.");
        }
        Ok(Plugin {
            description: clean(&manifest.description.unwrap_or_default()),
            version: manifest.version.unwrap_or_default(),
            source: folder.display().to_string(),
            origin: Origin { level: Level::CommandLine, file: folder.clone(), line: 0 },
            data: self.data_folder(&id).unwrap_or_default(),
            user_config: manifest.user_config,
            state: State::On,
            folder,
            id,
            ..Plugin::default()
        })
    }
}

fn fits(record: &Record, pin: Option<&PluginPin>) -> bool {
    pin.is_none_or(|pin| pin.sha256 == record.sha256)
}

fn short(id: &str) -> &str {
    id.split('@').next().unwrap_or(id)
}

/// A name that is safe as a folder and in `name@marketplace`.
fn is_plain(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && !name.starts_with(['.', '-'])
        && name.chars().all(|letter| letter.is_ascii_alphanumeric() || matches!(letter, '-' | '_' | '.'))
}

const MANIFEST: &str = ".claude-plugin/plugin.json";
const MARKETPLACE: &str = ".claude-plugin/marketplace.json";

#[derive(Debug, Clone, Default)]
struct Manifest {
    name: Option<String>,
    version: Option<String>,
    description: Option<String>,
    needs: Vec<Value>,
    user_config: Option<Value>,
    whole: Value,
}

impl Manifest {
    fn needs(&self, market: &str) -> Vec<String> {
        let text = |value: &Value, key: &str| value.get(key).and_then(Value::as_str).map(str::to_owned);
        self.needs
            .iter()
            .filter_map(|need| {
                need.as_str().map(str::to_owned).or_else(|| {
                    Some(format!(
                        "{}@{}",
                        text(need, "name")?,
                        text(need, "marketplace").unwrap_or_else(|| market.to_owned())
                    ))
                })
            })
            .map(|need| if need.contains('@') { need } else { format!("{need}@{market}") })
            .collect()
    }
}

/// Reads JSON of a plugin or marketplace, with comments allowed.
fn read_json(path: &Path) -> Result<Option<Value>, PluginError> {
    let shown = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    match files::read(path, 8 << 20) {
        Ok(content) => {
            let text = String::from_utf8_lossy(&content.bytes);
            let parsed = jsonc::parse(&text);
            match parsed.faults.first() {
                Some(fault) => refused(format!("{shown}, line {}: {}", fault.line, fault.message)),
                None => Ok(parsed.root.map(|root| root.to_value())),
            }
        }
        Err(Unread::Missing) => Ok(None),
        Err(Unread::Unusable(why)) => refused(format!("{shown} can't be read: {why}.")),
    }
}

/// A plugin without a manifest is fine: its folders say what it has.
fn read_manifest(folder: &Path) -> Result<Manifest, PluginError> {
    let whole = read_json(&folder.join(MANIFEST))?.unwrap_or_else(|| json!({}));
    if !whole.is_object() {
        return refused("plugin.json must hold an object.");
    }
    let text = |key: &str| whole.get(key).and_then(Value::as_str).map(str::to_owned);
    Ok(Manifest {
        name: text("name"),
        version: text("version"),
        description: text("description"),
        needs: whole.get("dependencies").and_then(Value::as_array).cloned().unwrap_or_default(),
        user_config: whole.get("userConfig").cloned(),
        whole,
    })
}

struct Listing {
    name: String,
    root: Option<String>,
    plugins: Vec<Listed>,
}

struct Listed {
    name: String,
    description: String,
    version: Option<String>,
    source: Value,
}

fn read_marketplace(folder: &Path) -> Result<Listing, PluginError> {
    let Some(value) = read_json(&folder.join(MARKETPLACE))? else {
        return refused("This is not a marketplace: it has no .claude-plugin/marketplace.json.");
    };
    let text = |value: &Value, key: &str| value.get(key).and_then(Value::as_str).map(str::to_owned);
    let name = text(&value, "name").unwrap_or_default();
    if !is_plain(&name) || [DIRECT, "folder"].contains(&name.as_str()) {
        return refused(format!("`{}` can't be the name of a marketplace.", clean(&name)));
    }
    let Some(list) = value.get("plugins").and_then(Value::as_array) else {
        return refused("marketplace.json has no list of `plugins`.");
    };
    let plugins = list.iter().filter_map(|entry| {
        let name = text(entry, "name").filter(|name| is_plain(name))?;
        let source = entry.get("source").cloned().unwrap_or_else(|| json!(format!("./{name}")));
        Some(Listed {
            description: text(entry, "description").unwrap_or_default(),
            version: text(entry, "version"),
            name,
            source,
        })
    });
    let root = value.get("metadata").and_then(|meta| text(meta, "pluginRoot"));
    Ok(Listing { name, root, plugins: plugins.collect() })
}

/// The one-line form of a marketplace source in the settings.
fn address_of(source: &Value) -> Option<String> {
    let text = |key: &str| source.get(key).and_then(Value::as_str);
    let base = source.as_str().or_else(|| text("repo")).or_else(|| text("url")).or_else(|| text("path"))?;
    Some(match text("ref") {
        Some(reference) if !base.contains('#') => format!("{base}#{reference}"),
        _ => base.to_owned(),
    })
}

/// Where files come from.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Source {
    Folder(PathBuf),
    Git {
        url: String,
        /// A branch or tag.
        reference: Option<String>,
        commit: Option<String>,
        /// The folder inside the repository.
        inside: Option<String>,
    },
}

impl Source {
    /// Reads what a person typed.
    fn read(text: &str, cwd: &Path, config: &Config) -> Result<Self, PluginError> {
        let text = text.trim();
        if text.is_empty()
            || text.starts_with('-')
            || text.contains("::")
            || text.chars().any(char::is_control)
        {
            return refused(format!("`{}` is not a place to install from.", clean(text)));
        }
        let looks_local = text.starts_with(['.', '/', '~', '\\']) || Path::new(text).is_absolute();
        let (address, reference) = match text.split_once('#') {
            Some((address, reference)) => (address, Some(reference.to_owned())),
            None => (text, None),
        };
        let git =
            |url: String, reference: Option<String>| Self::Git { url, reference, commit: None, inside: None };
        if looks_local {
            let folder = normal(&config.paths().resolve(cwd, text));
            return if folder.is_dir() {
                Ok(Self::Folder(folder))
            } else {
                refused(format!("There is no folder {}.", folder.display()))
            };
        }
        if address.starts_with("http://") {
            return refused("An address with http:// can be changed on the way. Use https://.");
        }
        if address.starts_with("https://") && address.ends_with(".json") {
            return refused("Give the repository or folder that holds the marketplace, not its JSON file.");
        }
        if ["https://", "ssh://", "file://", "git@"].iter().any(|start| address.starts_with(start)) {
            return Ok(git(address.to_owned(), reference));
        }
        let (repo, reference) = match (address.split_once('@'), reference) {
            (Some((repo, reference)), None) => (repo, Some(reference.to_owned())),
            (_, reference) => (address, reference),
        };
        let mut parts = repo.split('/');
        match (parts.next(), parts.next(), parts.next()) {
            (Some(owner), Some(name), None) if is_plain(owner) && is_plain(name) => {
                Ok(git(format!("https://github.com/{repo}"), reference))
            }
            _ => refused(format!("`{}` is not `owner/repo`, a Git address or a folder.", clean(text))),
        }
    }

    /// Reads the `source` of a plugin in a marketplace.
    fn listed(source: &Value, base: &Path, root: Option<&str>) -> Result<Self, PluginError> {
        let text = |key: &str| source.get(key).and_then(Value::as_str).map(str::to_owned);
        if let Some(path) = source.as_str() {
            let inside = normal(Path::new(path.trim_start_matches("./")));
            let rooted = root.map_or(base.to_owned(), |root| base.join(root.trim_start_matches("./")));
            let folder = normal(&rooted.join(inside));
            let real = files::canonical(&folder).map_err(|_| {
                PluginError::Refused(format!("The marketplace has no folder `{}`.", clean(path)))
            })?;
            return if real.starts_with(files::canonical(base)?) {
                Ok(Self::Folder(real))
            } else {
                refused("The plugin's path leaves the marketplace.")
            };
        }
        let kind = text("source").unwrap_or_default();
        let url = match kind.as_str() {
            "github" => text("repo")
                .filter(|repo| repo.split('/').count() == 2 && repo.split('/').all(is_plain))
                .map(|repo| format!("https://github.com/{repo}")),
            "url" | "git" | "git-subdir" => text("url"),
            other => {
                return refused(format!(
                    "Plugins from `{}` are not supported, because getting them could run something. Ask for a Git source.",
                    clean(other)
                ));
            }
        };
        let fine = |url: &String| {
            ["https://", "ssh://", "file://", "git@"].iter().any(|start| url.starts_with(start))
                && !url.contains("::")
                && !url.chars().any(char::is_control)
        };
        let Some(url) = url.filter(fine) else {
            return refused("The marketplace gives no usable Git address for it.");
        };
        Ok(Self::Git {
            url,
            reference: text("ref"),
            commit: text("sha").or_else(|| text("commit")),
            inside: text("path"),
        })
    }

    fn address(&self) -> String {
        match self {
            Self::Folder(path) => path.display().to_string(),
            Self::Git { url, reference: Some(reference), .. } => format!("{url}#{reference}"),
            Self::Git { url, .. } => url.clone(),
        }
    }

    /// Puts the files into an empty folder and says which commit they are.
    fn fetch(&self, target: &Path) -> Result<Option<String>, PluginError> {
        match self {
            Self::Folder(folder) => {
                copy_tree(folder, target)?;
                Ok(None)
            }
            Self::Git { url, reference, commit, .. } => {
                if let Some(bad) = reference.iter().chain(commit).find(|name| {
                    name.starts_with('-')
                        || name.chars().any(|letter| letter.is_whitespace() || letter.is_control())
                }) {
                    return refused(format!("`{}` is not a branch, tag or commit.", clean(bad)));
                }
                if let Some(commit) = commit.as_ref().filter(|commit| {
                    commit.len() != 40 || !commit.bytes().all(|byte| byte.is_ascii_hexdigit())
                }) {
                    return refused(format!("`{}` is not a whole commit id.", clean(commit)));
                }
                let repo = target.join("repo");
                let repo_text = repo.to_string_lossy().into_owned();
                let mut clone = vec![
                    "clone",
                    "--quiet",
                    "--no-checkout",
                    "--no-tags",
                    "--template=",
                    "--no-recurse-submodules",
                ];
                if commit.is_none() {
                    clone.extend(["--depth", "1", "--single-branch"]);
                    if let Some(reference) = reference {
                        clone.extend(["--branch", reference]);
                    }
                }
                clone.extend(["--", url, &repo_text]);
                git(target, &clone)?;
                git(&repo, &["checkout", "--quiet", "--detach", commit.as_deref().unwrap_or("HEAD"), "--"])?;
                let head = git(&repo, &["rev-parse", "HEAD"])?.trim().to_owned();
                if commit.as_ref().is_some_and(|commit| !commit.eq_ignore_ascii_case(&head)) {
                    return refused("Git gave another commit than the one asked for.");
                }
                let whole = target.with_extension("whole");
                fs::create_dir_all(&whole)?;
                let whole = Draft(whole);
                copy_tree(&repo, &whole.0)?;
                replace_folder(&whole.0, target)?;
                Ok(Some(head))
            }
        }
    }

    /// The plugin's own folder inside what was fetched.
    fn inside(&self, whole: &Path) -> Result<PathBuf, PluginError> {
        let Self::Git { inside: Some(inside), .. } = self else { return Ok(whole.to_owned()) };
        let folder = files::canonical(&whole.join(inside)).map_err(|_| {
            PluginError::Refused(format!("The repository has no folder `{}`.", clean(inside)))
        })?;
        if folder.starts_with(files::canonical(whole)?) {
            Ok(folder)
        } else {
            refused("The plugin's path leaves the repository.")
        }
    }
}

/// Runs Git so that nothing of the repository can run: no hooks, no file system monitor, no
/// strange protocols, no questions.
fn git(folder: &Path, args: &[&str]) -> Result<String, PluginError> {
    let nowhere = if cfg!(windows) { "NUL" } else { "/dev/null" };
    let mut command = Command::new("git");
    for setting in [
        &format!("core.hooksPath={nowhere}"),
        "core.fsmonitor=false",
        "core.autocrlf=false",
        "core.symlinks=true",
        "protocol.ext.allow=never",
        "submodule.recurse=false",
        "advice.detachedHead=false",
    ] {
        command.args(["-c", setting]);
    }
    for name in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_OBJECT_DIRECTORY",
        "GIT_COMMON_DIR",
        "GIT_TEMPLATE_DIR",
    ] {
        command.env_remove(name);
    }
    if std::env::var_os("GIT_SSH_COMMAND").is_none() {
        command.env("GIT_SSH_COMMAND", "ssh -oBatchMode=yes");
    }
    let started = command
        .args(args)
        .current_dir(folder)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_LFS_SKIP_SMUDGE", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();
    let mut child = match started {
        Ok(child) => child,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return refused("Git is needed to install from a repository, and it was not found.");
        }
        Err(error) => return Err(error.into()),
    };
    // Both outputs are read while it runs, so that a full pipe can't hold it up.
    let read = |mut pipe: Box<dyn Read + Send>| {
        std::thread::spawn(move || {
            let mut text = Vec::new();
            // What was read before an error is still worth showing.
            let _ = pipe.read_to_end(&mut text);
            String::from_utf8_lossy(&text).into_owned()
        })
    };
    let out = child.stdout.take().map(|pipe| read(Box::new(pipe)));
    let err = child.stderr.take().map(|pipe| read(Box::new(pipe)));
    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if start.elapsed() > GIT_TIME {
            child.kill()?;
            child.wait()?;
            return refused(format!("Git took longer than {} seconds and was stopped.", GIT_TIME.as_secs()));
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    let text = |pipe: Option<std::thread::JoinHandle<String>>| {
        pipe.and_then(|pipe| pipe.join().ok()).unwrap_or_default()
    };
    let (out, err) = (text(out), text(err));
    if !status.success() {
        let why = clean(err.trim()).chars().take(600).collect::<String>();
        return refused(format!("Git could not get it: {why}"));
    }
    Ok(out)
}

/// Copies the files of a folder. Leaves `.git` out, takes the content of links that stay inside,
/// and refuses everything that could write or read elsewhere.
fn copy_tree(from: &Path, to: &Path) -> Result<(), PluginError> {
    let root = files::canonical(from)?;
    let mut count = (0usize, 0u64);
    copy_folder(&root, &root, to, 0, &mut count)
}

fn copy_folder(
    root: &Path,
    from: &Path,
    to: &Path,
    depth: usize,
    count: &mut (usize, u64),
) -> Result<(), PluginError> {
    if depth > DEEPEST {
        return refused("Its folders are nested too deep.");
    }
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let (path, name) = (entry.path(), entry.file_name());
        if name == ".git" {
            continue;
        }
        let shown = || clean(&path.strip_prefix(root).unwrap_or(&path).display().to_string());
        let mut kind = entry.file_type()?;
        if kind.is_symlink() {
            let inside = files::canonical(&path).is_ok_and(|real| real.starts_with(root));
            if !inside {
                return refused(format!("`{}` is a link that leaves the plugin.", shown()));
            }
            kind = fs::metadata(&path)?.file_type();
            if kind.is_dir() {
                return refused(format!("`{}` is a link to a folder. Plugins can only link files.", shown()));
            }
        }
        if kind.is_dir() {
            copy_folder(root, &path, &to.join(&name), depth + 1, count)?;
        } else if kind.is_file() {
            count.0 += 1;
            count.1 += fs::metadata(&path)?.len();
            if count.0 > MOST_FILES || count.1 > MOST_BYTES {
                return refused(format!(
                    "It is too large: the limit is {MOST_FILES} files and {} MB.",
                    MOST_BYTES >> 20
                ));
            }
            fs::copy(&path, to.join(&name))?;
        } else {
            return refused(format!("`{}` is not a normal file.", shown()));
        }
    }
    Ok(())
}

/// One hash for the names and contents of all files.
fn hash_tree(folder: &Path) -> io::Result<String> {
    hashes_of(folder).map(|(whole, _)| whole)
}

/// The same, and a hash for each file by itself.
fn hashes_of(folder: &Path) -> io::Result<(String, BTreeMap<String, String>)> {
    let mut paths = Vec::new();
    let mut open = vec![folder.to_owned()];
    while let Some(next) = open.pop() {
        for entry in fs::read_dir(&next)? {
            let entry = entry?;
            let kind = entry.file_type()?;
            if kind.is_dir() {
                open.push(entry.path());
            } else if kind.is_file() {
                paths.push(entry.path());
            } else {
                return Err(io::Error::other("it holds a link that was not there"));
            }
            if paths.len() > MOST_FILES {
                return Err(io::Error::other("it holds too many files"));
            }
        }
    }
    let mut named: Vec<(String, PathBuf)> = paths
        .into_iter()
        .map(|path| (path.strip_prefix(folder).unwrap_or(&path).to_string_lossy().replace('\\', "/"), path))
        .collect();
    named.sort();
    let mut hasher = Sha256::new();
    let mut single = BTreeMap::new();
    for (name, path) in named {
        let content = fs::read(path)?;
        single.insert(name.clone(), files::hash(&content));
        hasher.update((name.len() as u64).to_le_bytes());
        hasher.update(name.as_bytes());
        hasher.update((content.len() as u64).to_le_bytes());
        hasher.update(&content);
    }
    Ok((hasher.finalize().iter().map(|byte| format!("{byte:02x}")).collect(), single))
}

/// Moves a finished folder into place.
fn replace_folder(from: &Path, to: &Path) -> io::Result<()> {
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent)?;
    }
    if to.exists() {
        fs::remove_dir_all(to)?;
    }
    fs::rename(from, to)
}

/// Every `cache/<marketplace>/<name>/<version>`.
fn versions_in(cache: &Path) -> Vec<PathBuf> {
    let folders = |folder: PathBuf| {
        fs::read_dir(folder)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.is_dir())
    };
    folders(cache.into()).flat_map(folders).flat_map(folders).collect()
}

/// Hooks and servers of a plugin.
#[derive(Default)]
struct Parts {
    hooks: Vec<Hook>,
    servers: Vec<McpServer>,
    problems: Vec<Problem>,
}

fn line_of(handler: &crate::HookHandler) -> String {
    let words =
        handler.command.iter().chain(handler.args.iter().flatten()).cloned().collect::<Vec<_>>().join(" ");
    [words]
        .into_iter()
        .chain(handler.url.clone())
        .chain(handler.prompt.clone())
        .find(|text| !text.is_empty())
        .unwrap_or_default()
}

fn parts_of(plugin: &Plugin) -> Parts {
    let mut parts = Parts::default();
    let manifest = read_manifest(&plugin.folder).unwrap_or_default();
    let name = short(&plugin.id).to_owned();
    let mut sources: Vec<(&str, PathBuf, Option<Value>)> = Vec::new();
    for (key, usual) in [("hooks", "hooks/hooks.json"), ("mcpServers", ".mcp.json")] {
        sources.push((key, plugin.folder.join(usual), None));
        match manifest.whole.get(key) {
            Some(value @ Value::Object(_)) => {
                sources.push((key, plugin.folder.join(MANIFEST), Some(value.clone())))
            }
            Some(other) => match inside_paths(&plugin.folder, other) {
                Ok(paths) => sources.extend(
                    paths.into_iter().filter(|path| !path.ends_with(usual)).map(|path| (key, path, None)),
                ),
                Err(why) => parts.problems.push(problem_at(&plugin.folder.join(MANIFEST), why)),
            },
            None => {}
        }
    }
    for (key, file, inline) in sources {
        let value = match inline.map(Some).map_or_else(|| read_json(&file), Ok) {
            Ok(Some(value)) => value,
            Ok(None) => continue,
            Err(why) => {
                parts.problems.push(problem_at(&file, why.to_string()));
                continue;
            }
        };
        let inner = value.get(key).cloned().unwrap_or(value);
        let node = Node::from_value(&json!({ key: inner }));
        let mut check = Check::new(Origin { level: Level::Plugin, file: file.clone(), line: 0 }, None);
        let node = check.object(node, crate::check::fields_of(&crate::Settings::SHAPE), "");
        parts.problems.append(&mut check.problems);
        let Some(node) = node.get(key) else { continue };
        let origin = Origin { level: Level::Plugin, file, line: 0 };
        if key == "hooks" {
            let events: BTreeMap<String, Vec<HookGroup>> =
                serde_json::from_value(node.to_value()).unwrap_or_default();
            let unknown = events.keys().filter_map(|event| crate::config::unknown_event(event));
            parts.problems.extend(unknown.map(|message| problem_at(&origin.file, message)));
            for (event, groups) in events {
                for group in groups {
                    parts.hooks.extend(group.hooks.into_iter().map(|handler| Hook {
                        event: event.clone(),
                        matcher: group.matcher.clone(),
                        handler,
                        origin: origin.clone(),
                        plugin: Some((plugin.id.clone(), plugin.folder.clone())),
                        hashes: plugin.hashes.clone(),
                    }));
                }
            }
        } else {
            let mut servers = node.to_value();
            fill_paths(&mut servers, plugin);
            let servers: BTreeMap<String, McpEntry> = serde_json::from_value(servers).unwrap_or_default();
            parts.servers.extend(servers.into_iter().map(|(server, entry)| McpServer {
                name: format!("{name}:{server}"),
                entry,
                origin: origin.clone(),
                plugin: Some(plugin.id.clone()),
                state: State::On,
                folder: Some(plugin.folder.clone()),
                hashes: plugin.hashes.clone(),
            }));
        }
    }
    parts
}

fn problem_at(file: &Path, message: String) -> Problem {
    Problem {
        severity: Severity::Warning,
        origin: Origin { level: Level::Plugin, file: file.into(), line: 0 },
        message,
    }
}

/// Puts the plugin's folders into the text of its servers.
fn fill_paths(value: &mut Value, plugin: &Plugin) {
    match value {
        Value::String(text) => {
            for (name, folder) in [("PLUGIN_ROOT", &plugin.folder), ("PLUGIN_DATA", &plugin.data)] {
                for prefix in ["CLAUDE", "BLINKCODE"] {
                    let mark = format!("${{{prefix}_{name}}}");
                    if text.contains(&mark) {
                        *text = text.replace(&mark, &folder.display().to_string());
                    }
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(|item| fill_paths(item, plugin)),
        Value::Object(map) => map.values_mut().for_each(|item| fill_paths(item, plugin)),
        _ => {}
    }
}

/// Paths a manifest names, each checked to stay in the plugin.
fn inside_paths(folder: &Path, value: &Value) -> Result<Vec<PathBuf>, String> {
    let names: Vec<&str> = match value {
        Value::String(name) => vec![name],
        Value::Array(names) => names.iter().filter_map(Value::as_str).collect(),
        _ => Vec::new(),
    };
    let mut paths = Vec::new();
    for name in names {
        let path = normal(&folder.join(name));
        let leaves = Path::new(name)
            .components()
            .any(|part| matches!(part, Component::Prefix(_) | Component::RootDir));
        let real = files::canonical(&path);
        if leaves
            || !path.starts_with(folder)
            || real.is_ok_and(|real| !files::canonical(folder).is_ok_and(|folder| real.starts_with(folder)))
        {
            return Err(format!("path escapes plugin directory: `{}`", clean(name)));
        }
        paths.push(path);
    }
    Ok(paths)
}

/// Folders and files with skills, commands, agents and styles that a manifest names besides
/// the usual ones.
pub(crate) fn more_places(folder: &Path) -> Vec<(Thing, PathBuf)> {
    let Ok(manifest) = read_manifest(folder) else { return Vec::new() };
    [
        ("skills", Thing::Skill),
        ("commands", Thing::Command),
        ("agents", Thing::Agent),
        ("outputStyles", Thing::OutputStyle),
    ]
    .into_iter()
    .filter_map(|(key, kind)| Some((inside_paths(folder, manifest.whole.get(key)?).ok()?, kind)))
    .flat_map(|(paths, kind)| paths.into_iter().map(move |path| (kind, path)))
    .collect()
}
