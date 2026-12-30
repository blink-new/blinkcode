//! Puts one answer together from its stream.

use std::collections::HashSet;

use blinkcode_protocol::{
    EventBody, FinishReason, MaskStream, Masker, Message, ModelEvent, Part, Role, ToolCall,
};
use serde_json::Value;

use crate::repeat::RepeatWatch;

/// An answer while it arrives.
pub(crate) struct Draft {
    masker: Masker,
    parts: Vec<DraftPart>,
    /// Masks the text or reasoning that is open now.
    mask: Option<(Kind, MaskStream)>,
    text_watch: RepeatWatch,
    reasoning_watch: RepeatWatch,
    runaway: bool,
}

enum DraftPart {
    Text(String),
    Reasoning { text: String, opaque: Option<Value> },
    Call { index: usize, call: ToolCall, closed: bool },
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Text,
    Reasoning,
}

/// An answer that came to its end.
#[derive(Debug)]
pub(crate) struct Answer {
    pub message: Message,
    /// Calls that were cut in the middle. They are not in the message and never run.
    pub cut_calls: Vec<ToolCall>,
    pub finish: FinishReason,
}

impl Draft {
    pub fn new(masker: Masker) -> Self {
        Self {
            masker,
            parts: Vec::new(),
            mask: None,
            text_watch: RepeatWatch::default(),
            reasoning_watch: RepeatWatch::default(),
            runaway: false,
        }
    }

    /// Takes the next piece of the stream and gives what the screen should show of it.
    pub fn push(&mut self, event: ModelEvent) -> Vec<EventBody> {
        match event {
            ModelEvent::TextDelta { text } => self.write(Kind::Text, &text),
            ModelEvent::ReasoningDelta { text } => self.write(Kind::Reasoning, &text),
            ModelEvent::ReasoningOpaque { value } => {
                let shown = self.end_of_words();
                match self.parts.last_mut() {
                    Some(DraftPart::Reasoning { opaque: opaque @ None, .. }) => *opaque = Some(value),
                    // A signature or a hidden block that came alone still goes back in its place.
                    _ => self.parts.push(DraftPart::Reasoning { text: String::new(), opaque: Some(value) }),
                }
                shown
            }
            ModelEvent::ToolCallStart { index, id, name } => {
                let mut shown = self.end_of_words();
                shown.push(EventBody::ToolCallDelta {
                    call_id: id.clone(),
                    name: name.clone(),
                    arguments: String::new(),
                });
                self.parts.push(DraftPart::Call {
                    index,
                    call: ToolCall { id, name, arguments: String::new() },
                    closed: false,
                });
                shown
            }
            ModelEvent::ToolCallDelta { index, arguments } => self
                .open_call(index)
                .map(|(call, _)| {
                    call.arguments.push_str(&arguments);
                    EventBody::ToolCallDelta { call_id: call.id.clone(), name: call.name.clone(), arguments }
                })
                .into_iter()
                .collect(),
            ModelEvent::ToolCallEnd { index } => {
                if let Some((_, closed)) = self.open_call(index) {
                    *closed = true;
                }
                Vec::new()
            }
            ModelEvent::Start { .. }
            | ModelEvent::Usage { .. }
            | ModelEvent::Notice { .. }
            | ModelEvent::Finish { .. } => Vec::new(),
        }
    }

    /// The model writes the same words for ever.
    pub fn is_runaway(&self) -> bool {
        self.runaway
    }

    /// What the screen has not seen yet because it could have been half a key.
    pub fn end_of_words(&mut self) -> Vec<EventBody> {
        let Some((kind, mask)) = self.mask.take() else { return Vec::new() };
        shown(kind, mask.finish())
    }

    /// Roughly how much the model wrote, for a call whose count never came.
    pub fn written_tokens(&self) -> u64 {
        self.parts
            .iter()
            .map(|part| match part {
                DraftPart::Text(text) | DraftPart::Reasoning { text, .. } => crate::estimate_tokens(text),
                DraftPart::Call { call, .. } => crate::estimate_tokens(&call.arguments),
            })
            .sum()
    }

    /// The text so far, for an answer that never came to its end. Thinking without its end
    /// can't be sent back, half a call means nothing, and endless repeats would only start the
    /// next answer on the same path.
    pub fn into_partial_text(self) -> Option<String> {
        if self.runaway {
            return None;
        }
        let mut text = String::new();
        for part in self.parts {
            if let DraftPart::Text(piece) = part {
                text.push_str(&piece);
            }
        }
        (!text.trim().is_empty()).then(|| self.masker.mask(&text).into_owned())
    }

    /// `used` holds every call id of the conversation. An id that is missing or was used
    /// before gets a new one, so that each result finds its own call.
    pub fn finish(self, finish: FinishReason, used: &mut HashSet<String>) -> Answer {
        let mut parts = Vec::with_capacity(self.parts.len());
        let mut cut_calls = Vec::new();
        for part in self.parts {
            match part {
                DraftPart::Text(text) => {
                    parts.push(Part::Text { text: self.masker.mask(&text).into_owned() });
                }
                DraftPart::Reasoning { text, opaque } => parts.push(Part::Reasoning { text, opaque }),
                DraftPart::Call { call, closed: false, .. } => cut_calls.push(call),
                DraftPart::Call { mut call, .. } => {
                    call.id = unique_id(call.id, used);
                    parts.push(Part::ToolCall(call));
                }
            }
        }
        Answer { message: Message { role: Role::Assistant, parts }, cut_calls, finish }
    }

    fn write(&mut self, kind: Kind, piece: &str) -> Vec<EventBody> {
        if piece.is_empty() {
            return Vec::new();
        }
        let mut out = Vec::new();
        if self.mask.as_ref().is_none_or(|(open, _)| *open != kind) {
            out = self.end_of_words();
            self.mask = Some((kind, self.masker.stream()));
        }
        match (kind, self.parts.last_mut()) {
            (Kind::Text, Some(DraftPart::Text(text))) => text.push_str(piece),
            (Kind::Text, _) => self.parts.push(DraftPart::Text(piece.to_owned())),
            (Kind::Reasoning, Some(DraftPart::Reasoning { text, opaque: None })) => text.push_str(piece),
            (Kind::Reasoning, _) => {
                self.parts.push(DraftPart::Reasoning { text: piece.to_owned(), opaque: None });
            }
        }
        let watch = match kind {
            Kind::Text => &mut self.text_watch,
            Kind::Reasoning => &mut self.reasoning_watch,
        };
        if let Some(DraftPart::Text(whole) | DraftPart::Reasoning { text: whole, .. }) = self.parts.last() {
            self.runaway |= watch.push(piece, whole);
        }
        if let Some((_, mask)) = &mut self.mask {
            out.extend(shown(kind, mask.push(piece)));
        }
        out
    }

    /// The newest call at this index, as long as it was not closed.
    fn open_call(&mut self, wanted: usize) -> Option<(&mut ToolCall, &mut bool)> {
        self.parts.iter_mut().rev().find_map(|part| match part {
            DraftPart::Call { index, call, closed } if *index == wanted && !*closed => Some((call, closed)),
            _ => None,
        })
    }
}

fn shown(kind: Kind, text: String) -> Vec<EventBody> {
    if text.is_empty() {
        return Vec::new();
    }
    vec![match kind {
        Kind::Text => EventBody::TextDelta { text },
        Kind::Reasoning => EventBody::ReasoningDelta { text },
    }]
}

impl Answer {
    pub fn has_text(&self) -> bool {
        self.message.parts.iter().any(|part| matches!(part, Part::Text { text } if !text.trim().is_empty()))
    }

    pub fn has_calls(&self) -> bool {
        self.message.tool_calls().next().is_some()
    }

    pub fn has_reasoning(&self) -> bool {
        self.message.parts.iter().any(|part| matches!(part, Part::Reasoning { text, .. } if !text.is_empty()))
    }
}

/// Some models number their calls (`functions.Bash:0`) and start again at zero in every
/// answer. The number is moved on, so the id keeps the form its model knows.
fn unique_id(id: String, used: &mut HashSet<String>) -> String {
    let (stem, first) = match id.rsplit_once(':').and_then(|(stem, n)| Some((stem, n.parse::<u64>().ok()?))) {
        Some((stem, number)) => (format!("{stem}:"), number),
        None if id.is_empty() => ("call_".to_owned(), 1),
        None => (format!("{id}_"), 2),
    };
    if !id.is_empty() && used.insert(id.clone()) {
        return id;
    }
    let mut number = first;
    loop {
        let candidate = format!("{stem}{number}");
        if used.insert(candidate.clone()) {
            return candidate;
        }
        number += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use blinkcode_protocol::Secret;
    use serde_json::json;

    fn draft(events: Vec<ModelEvent>) -> (Draft, Vec<EventBody>) {
        let mut draft = Draft::new(Masker::default());
        let shown = events.into_iter().flat_map(|event| draft.push(event)).collect();
        (draft, shown)
    }

    fn text(text: &str) -> ModelEvent {
        ModelEvent::TextDelta { text: text.into() }
    }
    fn thought(text: &str) -> ModelEvent {
        ModelEvent::ReasoningDelta { text: text.into() }
    }
    fn start(index: usize, id: &str) -> ModelEvent {
        ModelEvent::ToolCallStart { index, id: id.into(), name: "Read".into() }
    }
    fn arguments(index: usize, arguments: &str) -> ModelEvent {
        ModelEvent::ToolCallDelta { index, arguments: arguments.into() }
    }
    fn end(index: usize) -> ModelEvent {
        ModelEvent::ToolCallEnd { index }
    }

    fn calls(answer: &Answer) -> Vec<(&str, &str)> {
        answer.message.tool_calls().map(|call| (call.id.as_str(), call.arguments.as_str())).collect()
    }

    /// MODEL-079, MODEL-080, MODEL-100
    #[test]
    fn interleaved_calls_and_text_keep_their_order() {
        let (draft, _) = draft(vec![
            text("Now "),
            start(0, "a"),
            start(1, "b"),
            arguments(1, "{\"p\":"),
            arguments(0, "{"),
            arguments(1, "1}"),
            arguments(0, "}"),
            end(0),
            end(1),
            text("and"),
            start(0, "c"),
            arguments(0, "{}"),
            end(0),
        ]);
        let answer = draft.finish(FinishReason::Stop, &mut HashSet::new());
        assert_eq!(calls(&answer), [("a", "{}"), ("b", "{\"p\":1}"), ("c", "{}")]);
        assert!(matches!(&answer.message.parts[3], Part::Text { text } if text == "and"));
    }

    /// MODEL-102, MODEL-103
    #[test]
    fn a_call_cut_by_the_output_limit_is_taken_out_even_if_it_is_valid() {
        let (draft, _) =
            draft(vec![start(0, "a"), arguments(0, "{}"), end(0), start(1, "b"), arguments(1, "{}")]);
        let answer = draft.finish(FinishReason::Length, &mut HashSet::new());
        assert_eq!(calls(&answer), [("a", "{}")]);
        assert_eq!(answer.cut_calls.len(), 1);
    }

    /// MODEL-083, MODEL-084, MODEL-085, MODEL-087
    #[test]
    fn every_call_of_a_conversation_has_its_own_id() {
        let mut used = HashSet::new();
        let ids = |ids: &[&str], used: &mut HashSet<String>| -> Vec<String> {
            ids.iter().map(|id| unique_id((*id).to_owned(), used)).collect()
        };
        assert_eq!(
            ids(&["functions.Bash:0", "functions.Read:1"], &mut used),
            ["functions.Bash:0", "functions.Read:1"]
        );
        assert_eq!(
            ids(&["functions.Bash:0", "x", "x", "", ""], &mut used),
            ["functions.Bash:1", "x", "x_2", "call_1", "call_2"]
        );
    }

    /// MODEL-142, MODEL-143, MODEL-145
    #[test]
    fn thinking_and_its_signature_stay_in_place() {
        let opaque = |value: Value| ModelEvent::ReasoningOpaque { value };
        let (draft, _) = draft(vec![
            thought("a "),
            thought("\n"),
            opaque(json!("S1")),
            opaque(json!("hidden")),
            thought("b"),
            opaque(json!("S2")),
            text("done"),
        ]);
        let answer = draft.finish(FinishReason::Stop, &mut HashSet::new());
        let reasoning =
            |text: &str, opaque| Part::Reasoning { text: text.into(), opaque: Some(json!(opaque)) };
        assert_eq!(
            answer.message.parts,
            [
                reasoning("a \n", "S1"),
                reasoning("", "hidden"),
                reasoning("b", "S2"),
                Part::Text { text: "done".into() }
            ]
        );
    }

    /// MODEL-339
    #[test]
    fn a_key_in_two_pieces_is_shown_and_kept_masked() {
        let mut draft = Draft::new(Masker::new([Secret::new("sk-other-provider")]));
        let mut seen = String::new();
        for piece in ["It is blnk_ak_", "TESTTESTTEST and sk-other", "-provider"] {
            for event in draft.push(text(piece)) {
                if let EventBody::TextDelta { text } = event {
                    seen.push_str(&text);
                }
            }
        }
        for event in draft.end_of_words() {
            if let EventBody::TextDelta { text } = event {
                seen.push_str(&text);
            }
        }
        let answer = draft.finish(FinishReason::Stop, &mut HashSet::new());
        assert_eq!(seen, "It is blnk_ak_[hidden] and [hidden]");
        assert_eq!(answer.message.plain_text(), seen);
    }

    /// MODEL-144
    #[test]
    fn only_text_is_kept_of_an_answer_without_an_end() {
        let (draft, _) = draft(vec![thought("hm"), text("Let me "), text("look"), start(0, "a")]);
        assert_eq!(draft.into_partial_text().as_deref(), Some("Let me look"));
        let (draft, _) = draft_of_reasoning_only();
        assert_eq!(draft.into_partial_text(), None);
    }

    fn draft_of_reasoning_only() -> (Draft, Vec<EventBody>) {
        draft(vec![thought("hm"), text(" \n")])
    }
}
