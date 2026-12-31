//! Puts a stream together the way the engine does, for looking at the result.
// Each test program uses another part of it.
#![allow(dead_code)]

pub mod recorder;
pub mod scrub;

use blinkcode_protocol::{Cost, FinishReason, Message, ModelEvent, Part, Role, ToolCall, Usage};

/// Collects the events of one answer. It works for an answer that broke off as well: then
/// [`Answer::finish_reason`] is `None` and unfinished calls are left out.
#[derive(Debug, Clone, Default)]
pub struct Answer {
    parts: Vec<Part>,
    /// For each call: its number in the stream, its place in `parts`, and whether it is complete.
    calls: Vec<(usize, usize, bool)>,
    model: Option<String>,
    id: Option<String>,
    usage: Option<Usage>,
    cost: Option<Cost>,
    finish: Option<FinishReason>,
}

impl Answer {
    pub fn push(&mut self, event: &ModelEvent) {
        match event {
            ModelEvent::Start { model, id } => {
                self.model.clone_from(model);
                self.id.clone_from(id);
            }
            ModelEvent::TextDelta { text } => match self.parts.last_mut() {
                Some(Part::Text { text: all }) => all.push_str(text),
                _ => self.parts.push(Part::Text { text: text.clone() }),
            },
            ModelEvent::ReasoningDelta { text } => match self.parts.last_mut() {
                Some(Part::Reasoning { text: all, opaque: None }) => all.push_str(text),
                _ => self.parts.push(Part::Reasoning { text: text.clone(), opaque: None }),
            },
            ModelEvent::ReasoningOpaque { value } => match self.parts.last_mut() {
                Some(Part::Reasoning { opaque: opaque @ None, .. }) => *opaque = Some(value.clone()),
                _ => {
                    self.parts.push(Part::Reasoning { text: String::new(), opaque: Some(value.clone()) });
                }
            },
            ModelEvent::ToolCallStart { index, id, name } => {
                self.calls.push((*index, self.parts.len(), false));
                self.parts.push(Part::ToolCall(ToolCall {
                    id: id.clone(),
                    name: name.clone(),
                    arguments: String::new(),
                }));
            }
            ModelEvent::ToolCallDelta { index, arguments } => {
                if let Some((_, place, _)) = self.calls.iter().rev().find(|(number, ..)| number == index)
                    && let Some(Part::ToolCall(call)) = self.parts.get_mut(*place)
                {
                    call.arguments.push_str(arguments);
                }
            }
            ModelEvent::ToolCallEnd { index } => {
                if let Some(call) = self.calls.iter_mut().rev().find(|(number, ..)| number == index) {
                    call.2 = true;
                }
            }
            ModelEvent::Usage { usage, cost } => {
                self.usage = Some(*usage);
                self.cost = *cost;
            }
            ModelEvent::Notice { .. } => {}
            ModelEvent::Finish { reason } => self.finish = Some(*reason),
        }
    }

    /// The model that answered, when the provider said so.
    pub fn model(&self) -> Option<&str> {
        self.model.as_deref()
    }

    /// The provider's id of this call.
    pub fn id(&self) -> Option<&str> {
        self.id.as_deref()
    }

    pub fn usage(&self) -> Option<Usage> {
        self.usage
    }

    pub fn cost(&self) -> Option<Cost> {
        self.cost
    }

    /// `None` until the answer is complete.
    pub fn finish_reason(&self) -> Option<FinishReason> {
        self.finish
    }

    /// The message for the history, with complete calls only.
    pub fn into_message(self) -> Message {
        let cut: Vec<usize> =
            self.calls.iter().filter(|(_, _, complete)| !complete).map(|(_, place, _)| *place).collect();
        let parts = self
            .parts
            .into_iter()
            .enumerate()
            .filter(|(place, _)| !cut.contains(place))
            .map(|(_, part)| part)
            .collect();
        Message { role: Role::Assistant, parts }
    }
}
