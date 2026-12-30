//! Skills, commands, agents, output styles, plugins, MCP servers and hooks, as the rest of the
//! program sees them.
//!
//! **One rule for two things with the same name:** the strongest [`Level`] wins, so company,
//! command line, project, user. Inside a project the nearest folder wins, and inside a folder
//! `.blinkcode` before `.agents` before `.claude`. A skill wins over a command. What a plugin
//! brings is always called `plugin:name`, so it can't hide anything. Commands that come with
//! the program can't be replaced.

use std::{collections::BTreeMap, path::PathBuf};

use blinkcode_protocol::{PermissionMode, model::Effort};
use serde::Serialize;
use serde_json::Value;

use crate::{HookHandler, HookKind, McpEntry, Origin, RunFile, Transport, runs::Line, start::Hashes};

/// What skills, commands, agents and output styles have in common.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Entry {
    /// What to type or to call. Unique inside its kind.
    pub name: String,
    pub description: String,
    pub origin: Origin,
    /// The plugin it came with, as `name@marketplace`.
    pub plugin: Option<String>,
    pub state: State,
    /// Others with the same name that this one hides.
    pub hides: Vec<Origin>,
}

/// Whether something can be used, and if not, why.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum State {
    #[default]
    On,
    NameOnly,
    PersonOnly,
    Off(Origin),
    /// The company refuses it. The text says so.
    Refused(String),
    /// It is from a project that isn't trusted, or it is new there.
    Held,
}

impl State {
    pub fn is_on(&self) -> bool {
        matches!(self, Self::On | Self::NameOnly | Self::PersonOnly)
    }
}

/// A skill, or a custom command: the same thing in one file.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Skill {
    pub entry: Entry,
    /// A file in `commands/`, not a folder with a `SKILL.md`.
    pub is_command: bool,
    /// The folder with its other files.
    pub folder: PathBuf,
    pub when_to_use: Option<String>,
    /// What to type after the name, such as `[file]`.
    pub argument_hint: Option<String>,
    /// Names for the arguments, in order, used as `$name`.
    pub argument_names: Vec<String>,
    /// Listed in the menu. False for knowledge only the model needs.
    pub for_person: bool,
    /// Listed to the model. False when only the person may start it.
    pub for_model: bool,
    /// Rules that hold while it runs. Empty until the project is trusted.
    pub allowed_tools: Vec<String>,
    pub disallowed_tools: Vec<String>,
    pub model: Option<String>,
    pub effort: Option<Effort>,
    /// Run it in an agent of its own, of the type `agent`.
    pub fork: bool,
    pub agent: Option<String>,
    pub background: Option<bool>,
    /// Offer it only when files that match are in use.
    pub paths: Vec<String>,
    pub shell: Option<String>,
    pub hooks: Vec<Hook>,
}

/// An agent definition. Its text is the agent's system prompt.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Agent {
    pub entry: Entry,
    /// `None` gives the usual tools. An empty list gives none.
    pub tools: Option<Vec<String>>,
    pub disallowed_tools: Vec<String>,
    /// `None` is the model of whoever starts it.
    pub model: Option<String>,
    pub effort: Option<Effort>,
    /// A wish. The engine never gives an agent more than its parent has.
    pub permission_mode: Option<PermissionMode>,
    pub max_turns: Option<u64>,
    /// Skills whose whole text it gets at the start.
    pub skills: Vec<String>,
    /// Servers by name, or defined right there.
    pub mcp_servers: BTreeMap<String, Option<McpEntry>>,
    pub hooks: Vec<Hook>,
    pub memory: Option<MemoryScope>,
    /// Work in a Git worktree of its own.
    pub worktree: bool,
    pub background: bool,
    /// Leave the instruction files out.
    pub omit_instructions: bool,
    pub color: Option<String>,
    pub initial_prompt: Option<String>,
    pub prompt: String,
}

/// Who a note is for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum MemoryScope {
    /// Every project.
    User,
    #[default]
    Project,
}

/// How answers are written.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct OutputStyle {
    pub entry: Entry,
    /// Keep the program's own instructions for writing code.
    pub keep_coding_instructions: bool,
    pub text: String,
}

/// An installed plugin, or a folder used as one.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Plugin {
    /// `name@marketplace`.
    pub id: String,
    pub description: String,
    pub version: String,
    pub commit: Option<String>,
    pub sha256: String,
    /// Its files. `${CLAUDE_PLUGIN_ROOT}` in what it brings.
    pub folder: PathBuf,
    /// A folder it may write to, kept when it is updated.
    pub data: PathBuf,
    /// Where it was installed from.
    pub source: String,
    /// What switched it on.
    pub origin: Origin,
    pub state: State,
    pub(crate) hashes: Hashes,
    /// Questions to ask the person, as the plugin's manifest has them. The answers go to
    /// `pluginOptions` in the settings.
    pub user_config: Option<Value>,
    /// Skills, agents and so on that it brings, with the tokens each costs at the start.
    pub parts: Vec<PluginPart>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginPart {
    pub kind: Kind,
    pub name: String,
    pub tokens: u64,
}

/// The kinds of things that can be switched on and off one by one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    Skill,
    Command,
    Agent,
    OutputStyle,
    McpServer,
    Plugin,
}

impl Kind {
    /// Its key inside `enabled` in the settings.
    pub fn key(self) -> &'static str {
        match self {
            Self::Skill => "skills",
            Self::Command => "commands",
            Self::Agent => "agents",
            Self::OutputStyle => "outputStyles",
            Self::McpServer => "mcpServers",
            Self::Plugin => "plugins",
        }
    }
}

/// An MCP server from the settings, `.mcp.json`, a plugin or the company.
#[derive(Clone, PartialEq)]
pub struct McpServer {
    /// Servers of a plugin are called `plugin:name`.
    pub name: String,
    /// As written, with `${VARIABLES}`. Show this one; it holds no expanded secret.
    pub entry: McpEntry,
    pub origin: Origin,
    pub plugin: Option<String>,
    pub state: State,
    /// The plugin's folder.
    pub(crate) folder: Option<PathBuf>,
    pub(crate) hashes: Hashes,
}

impl McpServer {
    pub(crate) fn new(name: String, entry: McpEntry, origin: Origin) -> Self {
        Self { name, entry, origin, plugin: None, state: State::On, folder: None, hashes: Hashes::default() }
    }

    /// The entry in the form of `.mcp.json`, variables not filled in.
    pub fn definition(&self) -> Value {
        serde_json::to_value(&self.entry).unwrap_or_default()
    }

    pub fn transport(&self) -> Transport {
        self.entry.transport.unwrap_or(if self.entry.command.is_none() && self.entry.url.is_some() {
            Transport::Http
        } else {
            Transport::Stdio
        })
    }
}

/// Values of variables and headers may be secrets, so only their names are printed.
impl std::fmt::Debug for McpServer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("McpServer")
            .field("name", &self.name)
            .field("command", &self.entry.command)
            .field("env", &self.entry.env.keys().collect::<Vec<_>>())
            .field("headers", &self.entry.headers.keys().collect::<Vec<_>>())
            .field("origin", &self.origin)
            .field("state", &self.state)
            .finish_non_exhaustive()
    }
}

/// One hook, ready to be matched and run.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Hook {
    pub event: String,
    pub matcher: Option<String>,
    pub(crate) handler: HookHandler,
    pub origin: Origin,
    /// The plugin it came with, and the folder `${CLAUDE_PLUGIN_ROOT}` stands for.
    pub plugin: Option<(String, PathBuf)>,
    pub(crate) hashes: Hashes,
}

impl Hook {
    /// What it does and how, without the command line. That comes only out of
    /// [`Config::clear_to_start`](crate::Config::clear_to_start), which looks at what it runs.
    pub fn handler(&self) -> HookHandler {
        HookHandler { command: None, args: None, ..self.handler.clone() }
    }

    /// The command line, or what it asks, calls or sends to, to show it to a person. Not to run it:
    /// hidden characters are written out.
    pub fn shown(&self) -> String {
        let lines = crate::runs::lines_of_hook(&self.handler);
        if lines.is_empty() {
            crate::check::clean(&self.handler.target())
        } else {
            crate::start::shown(&lines)
        }
    }
}

impl HookHandler {
    /// What a hook that isn't a command asks, calls or sends to.
    fn target(&self) -> String {
        let text = |text: &Option<String>| text.clone().unwrap_or_default();
        match self.kind {
            HookKind::Command => String::new(),
            HookKind::Http => text(&self.url),
            HookKind::Prompt => format!("asks a model: {}", text(&self.prompt)),
            HookKind::Agent => format!("asks an agent: {}", text(&self.prompt)),
            HookKind::McpTool => {
                format!("calls {} of the MCP server {}", text(&self.tool), text(&self.server))
            }
        }
    }
}

/// One permission rule. Relative paths in it start at `origin.base()`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PermissionRule {
    pub behavior: Behavior,
    pub rule: String,
    pub origin: Origin,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Behavior {
    Allow,
    Ask,
    Deny,
}

/// Something a project brings that can run, open or pay for something, and that the person
/// has not said yes to. This is the whole question: show it, and hand it to
/// [`Config::approve`](crate::Config::approve) after a yes. As text it is one sentence.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct HeldBack {
    /// The key it has in the file, such as `hooks` or `mcpServers`, or what it is.
    pub kind: String,
    pub name: String,
    /// What it would do: the command line, the address, the rule.
    pub what: String,
    pub origin: Origin,
    /// Changes when the thing changes. This is what the person says yes to.
    pub fingerprint: String,
    /// Files of the project it runs, new or changed since the last yes. The yes covers them with
    /// the content shown here.
    pub files: Vec<RunFile>,
    /// What can't be told about what it runs. Say this in the question.
    pub unclear: Vec<String>,
    #[serde(skip)]
    pub(crate) lines: Vec<Line>,
}

impl std::fmt::Display for HeldBack {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "`{}` waits for your yes", self.what)?;
        let names = |known: bool| {
            let files = self.files.iter().filter(|file| file.before.is_some() == known);
            files.map(|file| file.key.as_str()).collect::<Vec<_>>().join(", ")
        };
        let (changed, new) = (names(true), names(false));
        if !changed.is_empty() {
            write!(f, ". Changed since your last yes: {changed}")?;
        }
        if !new.is_empty() {
            write!(f, ". Files you haven't approved yet: {new}")?;
        }
        Ok(())
    }
}

/// One value for one key, for the view that explains where a setting comes from.
#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    pub value: Value,
    pub origin: Origin,
    /// Whether it counts, alone or together with others.
    pub counts: bool,
}
