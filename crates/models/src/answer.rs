//! From the pieces of a stream to the message that goes into the history.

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

    /// Whether there is nothing in it for anybody: no visible text and no call. Reasoning alone
    /// is not an answer.
    pub fn is_empty(&self) -> bool {
        self.calls.iter().all(|(_, _, complete)| !complete)
            && !self.parts.iter().any(|part| matches!(part, Part::Text { text } if !text.trim().is_empty()))
    }

    /// How many calls broke off before they were complete.
    pub fn cut_calls(&self) -> usize {
        self.calls.iter().filter(|(_, _, complete)| !complete).count()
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

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn collect(events: &[ModelEvent]) -> Answer {
        let mut answer = Answer::default();
        events.iter().for_each(|event| answer.push(event));
        answer
    }

    fn call(index: usize, id: &str) -> ModelEvent {
        ModelEvent::ToolCallStart { index, id: id.into(), name: "Read".into() }
    }

    fn piece(index: usize, arguments: &str) -> ModelEvent {
        ModelEvent::ToolCallDelta { index, arguments: arguments.into() }
    }

    #[test]
    fn pieces_become_one_message_in_order() {
        let opaque = json!({"signature": "S"});
        let answer = collect(&[
            ModelEvent::ReasoningDelta { text: "a \n".into() },
            ModelEvent::ReasoningOpaque { value: opaque.clone() },
            ModelEvent::ReasoningOpaque { value: json!(1) },
            ModelEvent::TextDelta { text: "Now".into() },
            ModelEvent::TextDelta { text: " this".into() },
            call(0, "a"),
            call(1, "b"),
            piece(1, "{\"p\":"),
            piece(0, "{}"),
            piece(1, "2}"),
            ModelEvent::ToolCallEnd { index: 0 },
            ModelEvent::ToolCallEnd { index: 1 },
            ModelEvent::Finish { reason: FinishReason::ToolCalls },
        ]);
        assert!(!answer.is_empty());
        let message = answer.into_message();
        assert_eq!(message.parts[0], Part::Reasoning { text: "a \n".into(), opaque: Some(opaque) });
        assert_eq!(message.parts[1], Part::Reasoning { text: String::new(), opaque: Some(json!(1)) });
        assert_eq!(message.plain_text(), "Now this");
        let calls: Vec<_> = message.tool_calls().map(|c| (c.id.as_str(), c.arguments.as_str())).collect();
        assert_eq!(calls, [("a", "{}"), ("b", "{\"p\":2}")]);
    }

    /// MODEL-102, MODEL-103
    #[test]
    fn a_call_that_broke_off_is_not_in_the_message() {
        let answer =
            collect(&[call(0, "a"), piece(0, "{}"), ModelEvent::ToolCallEnd { index: 0 }, call(1, "b")]);
        assert_eq!((answer.finish_reason(), answer.cut_calls()), (None, 1));
        assert_eq!(answer.into_message().tool_calls().count(), 1);
    }

    /// MODEL-152, MODEL-157, MODEL-158
    #[test]
    fn reasoning_and_white_space_are_not_an_answer() {
        assert!(collect(&[]).is_empty());
        assert!(
            collect(&[
                ModelEvent::ReasoningDelta { text: "hm".into() },
                ModelEvent::TextDelta { text: "\n\n  \n".into() },
                call(0, "a"),
            ])
            .is_empty()
        );
    }
}
