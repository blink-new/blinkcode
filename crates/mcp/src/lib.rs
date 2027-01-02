//! MCP: the tools, resources and prompts of other people's servers, and our own tools as a server.
//!
//! [`Mcp`] is the one owner of all connections of a program. Sessions and agents share it, so
//! eleven servers are eleven processes, however many agents run. It connects after the first
//! frame, side by side, and a server that hangs, crashes or floods is alone in its trouble.
//!
//! How the program uses it:
//!
//! 1. `Mcp::new` with [`Settings`] (what is configured, and what the person chose) and a
//!    [`Host`] (who answers a server's questions). Nothing starts yet.
//! 2. `Mcp::start` after the first frame.
//! 3. One [`Toolset`] for each session or agent gives the tools for every request.
//! 4. `Mcp::shutdown` at the end. No process of any server is left.
//!
//! Everything a server says is data: names, descriptions, results and questions are cleaned of
//! hidden characters and limited in size, and none of it can grant a permission.

#![cfg_attr(not(test), deny(clippy::disallowed_methods))]

mod admin;
mod client;
mod config;
mod connection;
mod content;
mod elsewhere;
mod error;
mod find_keys;
mod host;
mod import;
mod keys;
mod manager;
mod memory;
mod names;
mod oauth_http;
mod offer;
mod process;
mod remote;
mod schema;
mod serve;
mod server;
mod settings;
mod sign_in;
mod start;
mod status;
mod text;
mod tokens;
mod tool;
mod toolset;
mod variables;
mod wire;

pub use admin::{Added, NewServer, add, add_json, remove, reset};
pub use blinkcode_account::{Kept, SecretPlace, Vault, VaultError};
pub use blinkcode_config::Refusal;
pub use config::{Launch, OAuthConfig, Remote, ServerConfig, ToolFilter, Transport};
pub use elsewhere::{Elsewhere, find_elsewhere};
pub use error::Error;
pub use find_keys::has_keys;
pub use host::{
    Address, Answer, Choice, Field, FieldKind, Form, Host, LogLevel, NoHost, Sample, SampleRequest,
};
pub use import::{Found, Imported, Places, find_foreign, import};
pub use keys::Keys;
pub use manager::{Mcp, Options, Prompt, PromptArgument, Resource};
pub use serve::{Offered, Toolbox, serve, serve_stdio};
pub use settings::{Choices, Scope, ServerEntry, Settings};
pub use sign_in::SignIn;
pub use status::{ServerReview, ServerState, ServerStatus, ToolChange, ToolStatus};
pub use toolset::{ToolSearch, Toolset};
pub use variables::without_key_names;
