//! Agents of an earlier program: what became of them, and going on with one.

use std::sync::Arc;

use blinkcode_protocol::EventBody;
use tokio_util::sync::CancellationToken;

use super::Order;
use crate::{
    EarlierAgent,
    host::{AgentHost, Input},
};

impl AgentHost {
    /// Makes an agent of an earlier program again: the same kind with the same rights, on its
    /// model, and with all it had read and said.
    pub(super) fn revive(
        self: &Arc<Self>,
        earlier: &EarlierAgent,
        words: &str,
        stop: CancellationToken,
    ) -> Result<String, String> {
        let EarlierAgent { id, model, .. } = earlier;
        let new = "Start a new one and tell it what it needs.";
        let kind = earlier.kind.as_deref().ok_or_else(|| {
            format!("Agent {id} is from an older version, which didn't note what kind it was. {new}")
        })?;
        let known = self.shared.crew.definition(Some(kind));
        let kind = known.map_err(|_| format!("Agent {id} was of the kind {kind}, which is gone. {new}"))?;
        if kind.continues {
            return Err(format!("Agent {id} had a copy of the conversation as it was then. {new}"));
        }
        let messages = self.shared.parts.log.conversation_of(id);
        let messages =
            messages.ok_or_else(|| format!("What agent {id} did can't be read any more. {new}"))?;
        let order = Order {
            kind: kind.clone(),
            prompt: words.to_owned(),
            title: format!("{id}, continued"),
            model: Some(model.clone()),
            place: None,
            opening: None,
            tools: Vec::new(),
            heard: None,
            counted: true,
            stop,
        };
        self.enlist_as(order, Some((id.clone(), messages)))
    }

    /// Agents that were at work when the last program ended. Nothing of them runs any more, and
    /// both the person and the model have to know.
    pub(crate) fn tell_cut_off(&self, crew: &[EarlierAgent]) {
        let cut_off: Vec<&EarlierAgent> = crew.iter().filter(|agent| !agent.is_done).collect();
        for agent in &cut_off {
            let summary = "It was cut off when the program ended.".to_owned();
            self.emit(EventBody::AgentFinished { id: agent.id.clone(), ok: false, summary, cut_off: false });
        }
        if !cut_off.is_empty() {
            let names: Vec<String> =
                cut_off.iter().map(|agent| format!("{} ({})", agent.id, agent.name)).collect();
            self.deliver(Input::Aside(format!(
                "These agents were at work when the program ended, and were cut off: {}. What they had changed is \
                 there. To go on with one, call Task with `resume` set to its id; it remembers its work.",
                names.join(", ")
            )));
        }
    }
}
