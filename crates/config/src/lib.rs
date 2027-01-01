//! Everything that is read from files to decide how the program behaves and what the model is
//! told: settings, company policy, trust, instructions, notes, skills, agents and plugins.
//!
//! [`Config::load`] reads the settings and never fails because of a person's or a project's
//! file. Only a company policy that can't be followed stops the program.
//!
//! ```no_run
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! use blinkcode_config::{Config, Options, Paths};
//!
//! let config = Config::load(Options::new(Paths::from_env()?, std::env::current_dir()?))?;
//! let model = config.settings().model.clone();
//! for problem in config.problems() {
//!     // Show each one: `~/.config/blinkcode/settings.json:3: …`
//! }
//! if !config.held_back().is_empty() {
//!     // Ask whether to trust the project, then `config.trust_project(true)`.
//! }
//! # Ok(()) }
//! ```

mod agent_files;
mod check;
mod company;
mod config;
mod effect;
mod extension;
mod fetched_rules;
mod files;
mod fill;
mod front;
pub mod git;
mod instructions;
mod jsonc;
mod keys;
mod load_extensions;
mod loosens;
mod managed;
mod memory;
mod merge;
mod origin;
mod paths;
mod plugins;
mod policy;
mod project;
mod providers;
mod pull_request;
mod runs;
mod secrets;
mod settings;
mod shape;
mod spending;
mod start;
mod text;
mod tool_names;
mod trust;
mod variables;

pub use agent_files::{AgentPlace, AgentStamps, AgentWords, change_agent, delete_agent, read_agent};
pub use check::clean;
pub use company::CompanyRules;
pub use config::{Config, GUARDING_EVENTS, Options, WriteError, is_event};
pub use effect::{IDLE, Idle};
pub use extension::*;
pub use fetched_rules::{FRESH, LARGEST_RULES, RulesAnswer, RulesToFetch, keep_rules, rules_to_fetch};
pub use fill::{FillContext, FillError, Filled, FilledPart, split_args};
pub use instructions::{
    InstructionChange, InstructionFile, InstructionState, Instructions, Refuses, holds_login,
    render as render_instructions,
};
pub use jsonc::{Edit, read_json};
pub use keys::{SetError, Setting};
pub use load_extensions::Extensions;
pub use managed::Managed;
pub use memory::{Author, Memory, MemoryError, MemoryIndex, Note};
pub use origin::{Level, Levels, Origin, Problem, Severity};
pub use paths::{NoHome, Paths};
pub use plugins::{Download, Fetched, LanguageServer, MarketplaceInfo, Missing, Offer, PluginError, Plugins};
pub use policy::{
    Customization, ExtraPolicy, McpMatch, Policies, Policy, PolicyError, PolicySource, Refused, Versions,
};
pub use project::Project;
pub use pull_request::{ProjectFiles, PullRequest};
pub use secrets::{SECRET_VARIABLES, find_secrets, has_secret, hide_secrets, replace_secrets};
pub use settings::*;
pub use shape::settings_schema;
pub use spending::{Period, Room, SetAside, Spending, SpendingLimit, Totals};
pub use start::{Cleared, NotStarted, Program, Refusal, RunFile, Start};
pub use tool_names::{TOOLS, with_our_name};
pub use trust::Trust;
pub use variables::{Piece, names_in, pieces};
