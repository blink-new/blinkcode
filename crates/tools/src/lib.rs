//! The tools built into Blink Code.
//!
//! [`builtin`] makes one set for a session. The set remembers what belongs to the session:
//! the folder each agent's shell is in and the commands that run in the background.
//! Dropping the set ends them.
//!
//! Names and arguments follow what models were trained on. A wrong call is repaired when it
//! can mean only one thing (see [`args`]); otherwise the error says how to do it right.

pub mod args;
mod options;
mod session_tools;
mod tool;

use std::sync::Arc;

use blinkcode_api::Tool;

pub use options::{EditForm, SearchHit, SearchProvider, SearchQuery, ToolOptions};

/// Every built-in tool, for one session.
pub fn builtin(_options: ToolOptions) -> Vec<Arc<dyn Tool>> {
    session_tools::all()
}
