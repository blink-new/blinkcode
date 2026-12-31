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
    host::{AgentHost, Answered, PermissionQuestion},
};

/// More of a file than this is no help in a question, so its size is said instead.
const SHOWN: usize = 64 * 1024;

impl AgentHost {
    /// Asks the rules about every file as a write at its place in the project. The person asked for
    /// the result, so what they would only be asked about in general needs no second yes. One question
    /// for all files that need one, and where nobody can be asked it is a no.
    pub(crate) async fn may_deliver(self: &Arc<Self>, files: &[Delivered]) -> Result<(), Kept> {
        while !self.is_agreed(files).await? {}
        Ok(())
    }

    /// False when a new rule or mode ended the question, which is nobody's yes: then the files have to be
    /// looked at anew.
    async fn is_agreed(self: &Arc<Self>, files: &[Delivered]) -> Result<bool, Kept> {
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
            return Err(kept("Your rules close files that the result changes.", &closed));
        }
        if asked.is_empty() {
            return Ok(true);
        }
        if self.mode() == PermissionMode::DontAsk || !self.shared.is_attended() {
            return Err(kept(
                "The result changes files that need your yes, and nobody can be asked here.",
                &asked,
            ));
        }
        let files: Vec<&Delivered> = asked.iter().map(|(file, _)| *file).collect();
        let input = shown(&files);
        let question = PermissionQuestion {
            call: &ToolCall { id: "swarm-apply".into(), name: "Write".into(), arguments: input.to_string() },
            input: &input,
            access: &Access::Write { paths: files.iter().map(|file| file.path.clone()).collect() },
            reason: format!("The result of the swarm changes this. {}", reasons(&asked)),
            suggested_rule: None,
            destructive,
            of_hook: false,
        };
        // It has no turn that could be interrupted. A no ends it.
        match self.shared.ask_permission(self, question, &CancellationToken::new()).await {
            Some(Answered::Settled { .. }) => Ok(false),
            Some(Answered::Person { decision: Decision::Allow | Decision::AllowAlways { .. }, .. }) => {
                Ok(true)
            }
            Some(Answered::Person { decision: Decision::Deny { .. }, .. }) | None => {
                Err(kept("You said no to these files.", &asked[..]))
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
    all.join(" ")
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
