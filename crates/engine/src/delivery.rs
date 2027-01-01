//! The result of a swarm on its way into the person's folder: what the rules say about each file.
//! The tools of a worker ask them, but a command it runs in its copy can change any file of its
//! part, such as one that a rule closes or that decides what may run.

use std::sync::Arc;

use blinkcode_protocol::{Access, Decision, PermissionMode, ToolCall};
use blinkcode_swarm::{Delivered, Kept};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use crate::{
    PermissionCheck, Verdict,
    calls::masked,
    host::{AgentHost, PermissionQuestion},
};

/// More of a file than this is no help in a question, so its size is said instead.
const SHOWN: usize = 64 * 1024;

impl AgentHost {
    /// Asks the rules about every file as a write at its place in the project. The person asked for
    /// the result, so what they would only be asked about in general needs no second yes. One question
    /// for all files that need one, and where nobody can be asked it is a no.
    pub(crate) async fn may_deliver(self: &Arc<Self>, files: &[Delivered]) -> Result<(), Kept> {
        let (mut closed, mut asked) = (Vec::new(), Vec::new());
        let mut destructive = false;
        for file in files {
            match self.about(file) {
                Verdict::Allow { .. } => {}
                Verdict::Deny { reason } => closed.push((file, reason)),
                Verdict::Ask { reason, destructive: destroys, .. } => {
                    destructive |= destroys;
                    asked.push((file, reason));
                }
            }
        }
        if !closed.is_empty() {
            return Err(kept("Your rules block changes to these files.", &closed));
        }
        if asked.is_empty() {
            return Ok(());
        }
        if let Some(why) = self.shared.parts.permissions.refuses_questions() {
            return Err(kept(&format!("These file changes need approval, and {why}."), &asked));
        }
        if self.mode() == PermissionMode::DontAsk || !self.shared.is_attended() {
            return Err(kept("These file changes need approval, and this run can't ask for it.", &asked));
        }
        let files: Vec<&Delivered> = asked.iter().map(|(file, _)| *file).collect();
        // A command of a worker can have written the value of a secret into a file.
        let input = masked(shown(&files), &self.shared.masker);
        let question = PermissionQuestion {
            call: &ToolCall { id: "swarm-apply".into(), name: "Write".into(), arguments: input.to_string() },
            input: &input,
            access: &Access::Write { paths: files.iter().map(|file| file.path.clone()).collect() },
            reason: format!("The swarm would change these files. {}", reasons(&asked)),
            suggested_rule: None,
            destructive,
            leaves_sandbox: false,
            secret: None,
            by_mode: false,
        };
        // It has no turn that could be interrupted. A no ends it.
        let answered = self.shared.ask_permission(self, question, &CancellationToken::new()).await;
        match answered.map(|answered| answered.decision) {
            Some(Decision::Allow | Decision::AllowAlways { .. }) => Ok(()),
            Some(Decision::Deny { .. }) | None => {
                Err(kept("Changes to these files weren't approved.", &asked[..]))
            }
        }
    }

    fn about(&self, file: &Delivered) -> Verdict {
        let mode = match self.mode() {
            PermissionMode::Bypass => PermissionMode::Bypass,
            PermissionMode::Default
            | PermissionMode::AcceptEdits
            | PermissionMode::Plan
            | PermissionMode::Auto
            | PermissionMode::DontAsk => PermissionMode::AcceptEdits,
        };
        let access = Access::Write { paths: vec![file.path.clone()] };
        let input = json!({"file_path": file.path});
        self.verdict(&PermissionCheck { mode, ..self.check("Write", &input, &access) })
    }
}

fn kept(why: &str, files: &[(&Delivered, String)]) -> Kept {
    let names = files.iter().map(|(file, _)| file.name.clone()).collect();
    Kept { reason: format!("{why} {}", reasons(files)), files: names }
}

/// What the rules said, each thing once.
fn reasons(files: &[(&Delivered, String)]) -> String {
    let mut all: Vec<&str> = files.iter().map(|(_, reason)| reason.as_str()).collect();
    all.sort_unstable();
    all.dedup();
    all.into_iter()
        .map(
            |reason| {
                if reason.ends_with(['.', '?', '!']) { reason.to_owned() } else { format!("{reason}.") }
            },
        )
        .collect::<Vec<_>>()
        .join(" ")
}

/// What would be written, as the arguments of a call. For one file it has the form of the usual
/// tool, so that the screen shows it as a change.
fn shown(files: &[&Delivered]) -> Value {
    let text = |file: &Delivered| match &file.content {
        None => "(the file is deleted)".to_owned(),
        Some(content) if content.len() > SHOWN => format!("({} bytes)", content.len()),
        Some(content) => String::from_utf8_lossy(content).into_owned(),
    };
    match files {
        [file] if file.content.is_some() => json!({"file_path": file.path, "content": text(file)}),
        files => files.iter().map(|file| (file.name.clone(), Value::from(text(file)))).collect(),
    }
}
