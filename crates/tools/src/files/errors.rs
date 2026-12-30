//! What an edit broke, behind its result.

use std::path::PathBuf;

use blinkcode_api::{ToolContext, ToolOutput};
use blinkcode_protocol::ToolContent;

use crate::{Helper, tool::Shared};

pub struct Changed {
    pub path: PathBuf,
    /// Absent for a new file.
    pub before: Option<String>,
    pub after: String,
    /// It has a new name, and `before` says nothing about it.
    pub is_moved: bool,
}

/// A large patch is looked at in part: each file costs a wait.
const MOST_FILES: usize = 5;

/// Lay the files out and add the errors that were not there before, where that is switched on.
pub async fn after(
    shared: &Shared,
    context: &ToolContext,
    (mut output, changed): (ToolOutput, impl IntoIterator<Item = Changed>),
) -> ToolOutput {
    let mut changed: Vec<Changed> = changed.into_iter().collect();
    super::format::after(shared, context, &mut output, &mut changed).await;
    let Some(servers) = &shared.options.language_servers else { return output };
    let mode = context.session.permission_mode();
    let Some(confinement) = (shared.options.helpers)(mode, Helper::Found) else { return output };
    let mut found = Vec::new();
    for file in changed.into_iter().take(MOST_FILES) {
        let before = file.before.as_deref();
        tokio::select! {
            more = servers.errors_after(
                &context.commands, &confinement, &context.cwd, &file.path, before, &file.after,
            ) => {
                found.extend(more);
            }
            // The edit is made. Only the look at its errors is cut short.
            () = context.cancel.cancelled() => break,
        }
    }
    if let Some(first) = found.first() {
        let mut text = format!("New errors, says {}:", first.from);
        for problem in &found {
            let path = shared.shown(&problem.path, context);
            text.push_str(&format!("\n{path}:{}: {}", problem.line, problem.message));
        }
        output.content.push(ToolContent::Text { text });
    }
    output
}
