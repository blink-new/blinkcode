use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};

use blinkcode_config::Cleared;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{Error, Refusal, config::fingerprint};

/// Where a server was configured, strongest first: the same name in two places uses the first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    /// Company policy. It can't be changed or removed from here.
    Managed,
    /// Given on the command line, for this run only.
    Session,
    /// Yours, in this project only. Approved like one of the project, because its file lies in
    /// the project folder; `mcp add` counts as the approval.
    Local,
    /// Shared with everyone who works on this project. Runs only once trusted and approved.
    Project,
    /// Yours, in every project.
    User,
    Plugin,
}

impl Scope {
    /// Whether an entry from there may use a key we keep. Only the person writes these two files.
    /// In any other one a reference was copied, to get at a key of somebody else.
    pub(crate) fn may_have_keys(self) -> bool {
        matches!(self, Self::Local | Self::User)
    }
}

/// One server as a settings file has it.
#[derive(Debug, Clone, PartialEq)]
pub struct ServerEntry {
    pub name: String,
    pub scope: Scope,
    /// The entry as it is written, in the form of `.mcp.json`. Variables are not filled in.
    pub definition: Value,
    pub file: Option<PathBuf>,
    /// The settings hold the person's yes for exactly this entry, so it isn't asked about again.
    /// Without it an entry from the project folder waits for
    /// [`Mcp::approve_server`](crate::Mcp::approve_server).
    pub approved: bool,
}

impl ServerEntry {
    /// Stands for this exact entry. An approval holds for it alone. Keys that say nothing, such
    /// as an empty list, don't count, because a settings file is written back without them.
    pub(crate) fn fingerprint(&self) -> String {
        fn said(value: &Value) -> Value {
            match value {
                Value::Object(map) => {
                    let said = map.iter().map(|(key, value)| (key.clone(), said(value)));
                    let nothing = [json!(null), json!(false), json!([]), json!({})];
                    Value::Object(said.filter(|(_, value)| !nothing.contains(value)).collect())
                }
                other => other.clone(),
            }
        }
        fingerprint(&json!([self.name, self.scope, said(&self.definition)]))
    }
}

/// What the person decided inside the program. It is kept in their own data, for each project,
/// and never read from a file of the project: a project can't approve itself.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Choices {
    pub disabled_servers: BTreeSet<String>,
    /// By server, under the names the server gives its tools.
    pub disabled_tools: BTreeMap<String, BTreeSet<String>>,
    /// Servers of a project folder the person approved, with the fingerprint of what they approved. A
    /// changed command or address no longer matches, so it is asked about again.
    pub approved_servers: BTreeMap<String, String>,
    /// Project servers the person refused, in the same form.
    pub refused_servers: BTreeMap<String, String>,
}

/// The files, seen from here. `config` owns them; this crate only says what to change.
///
/// Called from many tasks and often, so it answers from memory. A change made in another window
/// counts as soon as `config` has read it.
pub trait Settings: Send + Sync {
    /// Every configured server of every scope, in any order.
    fn servers(&self) -> Vec<ServerEntry>;

    /// Whether the person trusts this folder. Until then nothing of [`Scope::Project`] runs.
    fn project_is_trusted(&self) -> bool;

    fn choices(&self) -> Choices;

    /// Change the choices as one step, so that two windows don't undo each other's change.
    fn change_choices(&self, change: &mut dyn FnMut(&mut Choices)) -> Result<(), Error>;

    /// Add, replace or (with `None`) remove one entry, and say which file changed.
    fn write_server(&self, scope: Scope, name: &str, definition: Option<&Value>) -> Result<PathBuf, Error>;

    /// The company's word on a server, asked before each start and each call. The entry has its
    /// variables filled in, so it may hold secrets. The error says who doesn't allow it.
    fn company_allows(&self, _server: &ServerEntry) -> Result<(), String> {
        Ok(())
    }

    /// The yes for the program of a server, or for the command that prints its headers, asked
    /// right before each start: `Config::clear_to_start` with this server and the folder of the
    /// project. What it holds back is shown as [`ServerState::HeldBack`](crate::ServerState).
    fn clear_to_start(&self, server: &ServerEntry) -> Result<Cleared, Refusal>;
}
