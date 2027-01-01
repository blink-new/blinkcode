//! The tools built into Blink Code.
//!
//! [`builtin`] makes one set for a session. The set remembers what belongs to the session:
//! the folder each agent's shell is in and the commands that run in the background.
//! Dropping the set ends them.
//!
//! Names and arguments follow what models were trained on. A wrong call is repaired when it
//! can mean only one thing (see [`args`]); otherwise the error says how to do it right.

pub mod args;
pub mod compare;
mod files;
mod options;
mod paths;
mod place;
mod search;
mod secret;
mod session_tools;
mod shell;
mod tool;
mod walk;
mod web;

use std::sync::Arc;

use blinkcode_api::Tool;
pub use blinkcode_lsp as lsp;
use tool::Shared;

pub use files::Formatters;
pub use options::{
    EditForm, Helper, HoldHelpers, PassesOver, PathOutside, RoomFor, SearchHit, SearchProvider, SearchQuery,
    Skips, ToolOptions, Variables, disk_has_room,
};
pub use secret::name_problem as secret_name_problem;
pub use shell::{Background, LeftRunning};
pub use web::{BlinkSearch, searches_of_this_person};

/// Opens the place that a question is about, by its real path. A link that came there since is not followed.
pub fn open_in_place(real_path: &std::path::Path) -> std::io::Result<std::fs::File> {
    place::Place::found(real_path.to_owned()).open()
}

/// Every built-in tool, for one session.
pub fn builtin(options: ToolOptions) -> Vec<Arc<dyn Tool>> {
    let shared = Arc::new(Shared::new(options));
    let mut tools: Vec<Arc<dyn Tool>> = vec![
        Arc::new(files::Read::new(Arc::clone(&shared))),
        match shared.options.edit_form {
            EditForm::Patch => Arc::new(files::ApplyPatch::new(Arc::clone(&shared))),
            EditForm::Replace | EditForm::Anchors | EditForm::Every => {
                Arc::new(files::Edit::new(Arc::clone(&shared)))
            }
        },
        Arc::new(files::NotebookEdit::new(Arc::clone(&shared))),
        Arc::new(search::Grep::new(Arc::clone(&shared))),
        Arc::new(search::Glob::new(Arc::clone(&shared))),
        Arc::new(shell::Bash::new(Arc::clone(&shared))),
        Arc::new(shell::BashOutput::new(Arc::clone(&shared))),
        Arc::new(shell::KillShell::new(Arc::clone(&shared))),
        Arc::new(web::WebFetch::new(Arc::clone(&shared))),
        Arc::new(secret::RequestSecret::new(Arc::clone(&shared))),
    ];
    // A patch makes files as well, and a second way to do it only invites mistakes.
    if shared.options.edit_form != EditForm::Patch {
        tools.insert(2, Arc::new(files::Write::new(Arc::clone(&shared))));
    }
    if shared.options.edit_form == EditForm::Every {
        tools.insert(3, Arc::new(files::ApplyPatch::new(Arc::clone(&shared))));
    }
    if !shared.options.search.is_empty() {
        tools.push(Arc::new(web::WebSearch::new(shared)));
    }
    tools.extend(session_tools::all());
    tools
}
