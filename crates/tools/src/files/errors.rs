//! What an edit broke, behind its result.

use std::path::PathBuf;

use blinkcode_api::{ToolContext, ToolOutput};
use blinkcode_protocol::ToolContent;

use crate::tool::Shared;

pub struct Changed {
    pub path: PathBuf,
    /// Absent for a new file.
    pub before: Option<String>,
    pub after: String,
}

/// Add the errors that were not there before, when that is switched on.
pub async fn after(
    shared: &Shared,
    context: &ToolContext,
    (mut output, changed): (ToolOutput, Option<Changed>),
) -> ToolOutput {
    let (Some(servers), Some(changed)) = (&shared.options.language_servers, changed) else { return output };
    let found = tokio::select! {
        found = servers.errors_after(
            &context.commands,
            &context.cwd,
            &changed.path,
            changed.before.as_deref(),
            &changed.after,
        ) => found,
        // The edit is made. Only the look at its errors is cut short.
        () = context.cancel.cancelled() => Vec::new(),
    };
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
