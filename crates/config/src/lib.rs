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

#![cfg_attr(not(test), deny(clippy::disallowed_methods))]

mod by_name;
mod check;
mod claude_sandbox;
mod company;
mod config;
mod effect;
mod extension;
mod fetched_rules;
mod files;
mod fill;
mod first_led;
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
#[cfg(unix)]
mod on_disk;
mod origin;
mod paths;
mod patterns;
mod plugins;
mod policy;
mod project;
mod providers;
mod pull_request;
mod runs;
mod secrets;
mod settings;
mod shape;
#[cfg(unix)]
mod shell;
mod spending;
mod start;
mod text;
mod tool_names;
mod trust;

pub use check::clean;
pub use company::CompanyRules;
pub use config::{Config, GUARDING_EVENTS, Options, WriteError, is_event};
pub use effect::{IDLE, Idle};
pub use extension::*;
pub use fetched_rules::{FRESH, LARGEST_RULES, RulesAnswer, RulesToFetch, keep_rules, rules_to_fetch};
pub use fill::{FillContext, FillError, Filled, FilledPart, split_args};
pub use first_led::{FirstLed, first_led, forget_first_led, has_first_led, keep_first_led};
pub use instructions::{
    InstructionChange, InstructionFile, InstructionState, Instructions, Refuses, holds_login,
    render as render_instructions,
};
pub use jsonc::{Edit, read_json};
pub use keys::{SetError, Setting};
pub use load_extensions::Extensions;
pub use managed::Managed;
pub use memory::{Author, Memory, MemoryError, MemoryIndex, Note};
#[cfg(unix)]
pub use on_disk::OnDisk;
pub use origin::{Level, Levels, Origin, Problem, Severity};
pub use paths::{NoHome, Paths, with_tilde};
pub use patterns::is_pattern;
pub use plugins::{Download, Fetched, LanguageServer, MarketplaceInfo, Missing, Offer, PluginError, Plugins};
pub use policy::{
    Customization, ExtraPolicy, McpMatch, Policies, Policy, PolicyError, PolicySource, Refused, Versions,
};
pub use project::Project;
pub use pull_request::{ProjectFiles, PullRequest};
pub use secrets::{
    SECRET_VARIABLES, asks_for, find_secrets, git_settings_hold_a_key, has_secret, hide_secrets,
    is_git_setting, keys_among, keys_on_view, names_a_key, replace_secrets,
};
pub use settings::*;
pub use shape::settings_schema;
#[cfg(unix)]
pub use shell::shell;
pub use spending::{Period, Room, SetAside, Spending, SpendingLimit, Totals};
pub use start::{Cleared, NotStarted, Program, Refusal, RunFile, Start};
pub use tool_names::{THEIRS, TOOLS, has_parameter, is_elsewhere, parameters, with_our_name};
pub use trust::Trust;
