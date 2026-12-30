//! What the engine needs from the rest of the program.

use std::{path::Path, sync::Arc};

use blinkcode_api::{CommandRunner, Confinement, FileJournal, ModelClient, Tool};
use blinkcode_protocol::{Access, Event, PermissionMode, RuleScope};
use serde_json::Value;

/// Everything a session is assembled from.
#[derive(Clone)]
pub struct Parts {
    pub model: Arc<dyn ModelClient>,
    pub catalog: Arc<dyn ModelCatalog>,
    pub tools: Vec<Arc<dyn Tool>>,
    pub commands: Arc<dyn CommandRunner>,
    pub files: Arc<dyn FileJournal>,
    pub permissions: Arc<dyn Permissions>,
    pub log: Arc<dyn SessionLog>,
}

/// What is known about each model.
pub trait ModelCatalog: Send + Sync {
    /// A model nobody knows gets careful defaults, never an error.
    fn info(&self, model: &str) -> ModelInfo;
}

#[derive(Debug, Clone, PartialEq)]
pub struct ModelInfo {
    pub context_window: u64,
    pub max_output_tokens: Option<u32>,
    /// `None` when nobody knows it. That is never shown as free.
    pub price: Option<Price>,
    pub accepts_images: bool,
}

impl Default for ModelInfo {
    fn default() -> Self {
        Self { context_window: 128_000, max_output_tokens: None, price: None, accepts_images: false }
    }
}

/// Dollars for a million tokens.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Price {
    pub input: f64,
    pub cached_input: f64,
    pub output: f64,
}

/// Decides what a call may do. Called for every tool call, so it must answer at once.
pub trait Permissions: Send + Sync {
    fn check(&self, request: &PermissionCheck<'_>) -> Verdict;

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
    /// An error means the event is not safe. The engine keeps it and tries again before it
    /// pays for another model call.
    fn append(&self, event: &Event) -> Result<(), String>;
}
