//! Moments that belong to no call of a tool: a command before its text goes in, a step that is
//! added or done, and another model.

use std::{path::PathBuf, sync::Arc};

use blinkcode_protocol::{EventBody, Part, TodoStatus};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use super::{Moment, Permission};
use crate::{
    host::{AgentHost, Input},
    lock,
};

/// The tool that keeps the list of steps.
pub(crate) const STEPS: &str = "TodoWrite";

/// What hooks said about a command the person typed.
pub(crate) enum Expansion {
    /// It goes in, with more for the model.
    With(Vec<String>),
    /// It doesn't, and the person hears why.
    Refused(String),
}

impl AgentHost {
    /// Asks the hooks before the text of a skill or a command goes into the conversation.
    pub(crate) async fn may_expand(
        self: &Arc<Self>,
        (name, arguments, source): (&str, &str, &str),
        typed: &str,
        cancel: &CancellationToken,
    ) -> Expansion {
        if !self.shared.hooks.has("UserPromptExpansion") {
            return Expansion::With(Vec::new());
        }
        let mut fields = json!({
            "expansion_type": "slash_command",
            "command_name": name,
            "command_args": arguments,
            "prompt": typed,
        });
        if !source.is_empty() {
            fields["command_source"] = json!(source);
        }
        let said = self.hooks(Moment::new("UserPromptExpansion", name, fields), cancel).await;
        match said.block.or(said.stop) {
            Some(reason) => Expansion::Refused(reason),
            None => Expansion::With(said.context),
        }
    }

    /// Asks the hooks about steps that are new or done in a call for the list. A step that is
    /// refused is taken out, and one that isn't done stays open. Gives what the model should know.
    pub(crate) async fn ask_about_steps(
        self: &Arc<Self>,
        input: &mut Value,
        cancel: &CancellationToken,
    ) -> Vec<String> {
        let set = &self.shared.hooks;
        let mut words = Vec::new();
        if !set.has("TaskCreated") && !set.has("TaskCompleted") {
            return words;
        }
        let before = lock(&self.todos).clone();
        let Some(steps) = input["todos"].as_array_mut() else { return words };
        let mut kept = Vec::with_capacity(steps.len());
        for (at, mut step) in std::mem::take(steps).into_iter().enumerate() {
            let subject = step["content"].as_str().unwrap_or_default().to_owned();
            let old = before.iter().find(|old| old.text == subject);
            let fields = json!({"task_id": (at + 1).to_string(), "task_subject": subject});
            if old.is_none() {
                let said = self.hooks(Moment::new("TaskCreated", "", fields.clone()), cancel).await;
                if let Some(reason) = said.block {
                    words.push(format!("A hook of the person did not let the step “{subject}” in: {reason}"));
                    continue;
                }
            }
            let is_done = step["status"] == "completed";
            if is_done && old.is_none_or(|old| old.status != TodoStatus::Done) {
                let said = self.hooks(Moment::new("TaskCompleted", "", fields), cancel).await;
                if let Some(reason) = said.block {
                    step["status"] = json!("in_progress");
                    words.push(format!(
                        "A hook of the person says that the step “{subject}” isn't done, so it stays open: \
                         {reason}"
                    ));
                }
            }
            kept.push(step);
        }
        *steps = kept;
        words
    }

    /// A command left the main conversation in another folder.
    pub(crate) fn moved_to(self: &Arc<Self>, to: PathBuf) {
        if self.id.is_none() {
            let from = std::mem::replace(&mut *lock(&self.shared.folder), to.clone());
            let fields = json!({"cwd": to, "old_cwd": from, "new_cwd": to});
            self.hooks_aside("CwdChanged", String::new(), fields);
        }
    }

    /// Asks the hooks before the person's choice of another model counts. `Err` says why it
    /// doesn't.
    pub(crate) async fn may_switch(self: &Arc<Self>, to: &str, tokens: u64) -> Result<(), String> {
        let moment = Moment::new("PreModelSwitch", to, self.of_switch(to, "command", tokens));
        let said = self.hooks(moment, &CancellationToken::new()).await;
        for text in said.context {
            self.emit(EventBody::Notice { text });
        }
        match (said.block.or(said.stop), said.permission) {
            (Some(reason), _) => Err(reason),
            // Whoever wants it all the same can switch the hook off, and that takes a decision.
            (None, Some(Permission::Ask)) => {
                Err(said.asks.unwrap_or_else(|| "a hook wants you to think about it first".into()))
            }
            (None, _) => Ok(()),
        }
    }

    /// Tells the hooks that another model works now. What they say reaches it with the next request.
    pub(crate) async fn switched(self: &Arc<Self>, fields: Value) {
        let Some(to) = fields["to_model"].as_str().map(str::to_owned) else { return };
        let said = self.hooks(Moment::new("PostModelSwitch", &to, fields), &CancellationToken::new()).await;
        for text in said.context {
            self.deliver(Input::Aside(format!("From a hook of the person: {text}")));
        }
    }

    pub(crate) fn of_switch(&self, to: &str, source: &str, tokens: u64) -> Value {
        let mut fields = json!({
            "from_model": lock(&self.wanted).model,
            "to_model": to,
            "requested_model": to,
            "source": source,
            "context_tokens": tokens,
        });
        if let Some(price) = self.shared.parts.catalog.info(to).price {
            // All of the conversation is new to the other model.
            fields["estimated_cache_write_usd"] = json!(tokens as f64 * price.input / 1_000_000.0);
            fields["pricing"] = json!("catalog");
        }
        fields
    }

    /// Gives a prompt back that a hook did not let through.
    pub(crate) fn refuse_prompt(&self, parts: Vec<Part>, reason: &str) {
        self.emit(EventBody::PromptsReturned { prompts: vec![parts] });
        self.emit(EventBody::Notice { text: format!("A hook did not let this through: {reason}") });
    }
}
