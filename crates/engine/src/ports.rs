//! What the engine needs from the rest of the program.

use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{SystemTime, UNIX_EPOCH},
};

use blinkcode_api::{CommandRunner, Confinement, FileJournal, ModelClient, Tool};
use blinkcode_protocol::{Access, Event, EventBody, PermissionMode, RuleScope, report::FileCount};
use serde_json::Value;

/// Everything a session is assembled from.
#[derive(Clone)]
pub struct Parts {
    pub model: Arc<dyn ModelClient>,
    pub catalog: Arc<dyn ModelCatalog>,
    /// Sent with every request.
    pub tools: Vec<Arc<dyn Tool>>,
    /// Only named at the start, and brought in when the model wants one.
    pub later_tools: Vec<Arc<dyn Tool>>,
    pub commands: Arc<dyn CommandRunner>,
    pub files: Arc<dyn Files>,
    pub permissions: Arc<dyn Permissions>,
    pub log: Arc<dyn SessionLog>,
}

/// What is known about each model.
pub trait ModelCatalog: Send + Sync {
    /// A model nobody knows gets careful defaults, never an error.
    fn info(&self, model: &str) -> ModelInfo;

    /// The full name of a model somebody named, or why it can't be used: it doesn't exist, or
    /// the company doesn't allow it.
    fn find(&self, name: &str) -> Result<String, String> {
        Ok(name.to_owned())
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ModelInfo {
    pub context_window: u64,
    pub max_output_tokens: Option<u32>,
    /// `None` when nobody knows it. That is never shown as free.
    pub price: Option<Price>,
    /// Make the conversation smaller at this size, though the window is larger.
    pub compact_at: Option<u64>,
}

impl Default for ModelInfo {
    fn default() -> Self {
        Self { context_window: 128_000, max_output_tokens: None, price: None, compact_at: None }
    }
}

/// Dollars for a million tokens.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Price {
    pub input: f64,
    pub cached_input: f64,
    pub output: f64,
}

/// The person's files, and what agents and their commands do to them. Every call may take as
/// long as the disk does.
pub trait Files: Send + Sync {
    /// The journal for one agent: what one has read, another has not seen.
    fn for_agent(&self, agent_id: Option<&str>) -> Arc<dyn FileJournal>;

    /// Called before a command runs that may write. `None` when it can't be watched.
    fn watch(&self, agent_id: Option<&str>, call_id: &str) -> Option<Box<dyn Watch>>;

    /// What this session changed since just before an event.
    fn changed_since(&self, event: u64) -> FileCount;
}

/// The files as they were before a command.
pub trait Watch: Send {
    /// How many of them the command changed. Called when it has ended, however it ended.
    fn finish(self: Box<Self>) -> usize;
}

/// Decides what a call may do. Called for every tool call, so it must answer at once.
pub trait Permissions: Send + Sync {
    fn check(&self, request: &PermissionCheck<'_>) -> Verdict;

    /// Whether a call is one a rule such as `Bash(git *)` speaks about. Used for the `if` of a
    /// hook. A rule nobody can read fits, so that a guard with a mistake in it still guards.
    fn rule_fits(&self, _rule: &str, _request: &PermissionCheck<'_>) -> bool {
        true
    }

    /// Keep a rule the person chose with "always allow".
    fn remember(&self, rule: &str, scope: RuleScope) -> Result<(), String>;
}

#[derive(Debug, Clone, Copy)]
pub struct PermissionCheck<'a> {
    pub tool: &'a str,
    pub input: &'a Value,
    pub access: &'a Access,
    pub mode: PermissionMode,
    pub cwd: &'a Path,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Verdict {
    Allow {
        /// The rule or mode that allowed it, for the record.
        by: String,
        confinement: Confinement,
    },
    Ask {
        reason: String,
        /// The rule "always allow" would add.
        suggested_rule: Option<String>,
        /// It can destroy something, so a yes should take more than one careless key.
        destructive: bool,
        /// What applies when the person says yes.
        confinement: Confinement,
    },
    Deny {
        /// Told to the model, so it can find another way.
        reason: String,
    },
}

/// Where recorded events go. The order of the calls is the order of the file.
pub trait SessionLog: Send + Sync {
    /// Gives the event its number and its time, and saves it.
    fn append(&self, agent_id: Option<&str>, body: EventBody) -> Event;

    /// Why some events are only in memory at the moment, after trying once more to save them.
    /// No paid call is made while there is a reason.
    fn unsaved(&self) -> Option<String>;
}

/// Numbers events and keeps nothing, for a run that leaves no session behind.
#[derive(Debug, Default)]
pub struct Unrecorded {
    seq: AtomicU64,
}

impl SessionLog for Unrecorded {
    fn append(&self, agent_id: Option<&str>, body: EventBody) -> Event {
        let seq = self.seq.fetch_add(1, Ordering::Relaxed) + 1;
        let at = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_millis() as u64);
        Event { seq, at, agent_id: agent_id.map(str::to_owned), body }
    }

    fn unsaved(&self) -> Option<String> {
        None
    }
}
