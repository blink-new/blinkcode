use std::collections::HashSet;

use blinkcode_api::ModelError;
use blinkcode_protocol::{Cost, FinishReason, ModelEvent, PaidInCredits, Usage};
use serde_json::{Value, json};

use crate::{Prices, history::Origin, json::Halves, names::Names};

/// The id of a call has about thirty letters.
const LONGEST_ID: usize = 200;

/// Why an answer can't go on.
#[derive(Debug)]
pub(crate) enum Trouble {
    /// The provider said so, in its own words.
    Said(Value),
    Sorted(ModelError),
}

/// Builds the one stream of events that all forms end in, and keeps its promises: `Start`
/// comes first and once, a call that was cut off never gets its end, usage counts once, and
/// `Finish` comes last.
pub(crate) struct Emitter {
    pub origin: Origin,
    names: Names,
    prices: Option<Prices>,
    /// The prices are the person's own, so they count before what the provider says.
    pub own_prices: bool,
    /// The provider's id of this call, from the header.
    id: Option<String>,
    events: Vec<ModelEvent>,
    started: bool,
    has_text: bool,
    calls: Vec<Call>,
    ids: HashSet<String>,
    /// The event being read has halves of emojis in it.
    pub halves: bool,
    text_halves: Halves,
    reasoning_halves: Halves,
    usage: Option<Usage>,
    reported: Option<f64>,
    paid: Option<PaidInCredits>,
    notices: Vec<String>,
    finish: Option<FinishReason>,
    /// The form's own last event came. What follows it doesn't count.
    pub done: bool,
}

struct Call {
    arguments: String,
    halves: Halves,
    /// The provider said that nothing more comes for it.
    closed: bool,
    ended: bool,
}

impl Emitter {
    pub fn new(origin: Origin, names: Names, prices: Option<Prices>, id: Option<String>) -> Self {
        Self {
            origin,
            names,
            prices,
            own_prices: false,
            id,
            events: Vec::new(),
            started: false,
            has_text: false,
            calls: Vec::new(),
            ids: HashSet::new(),
            halves: false,
            text_halves: Halves::default(),
            reasoning_halves: Halves::default(),
            usage: None,
            reported: None,
            paid: None,
            notices: Vec::new(),
            finish: None,
            done: false,
        }
    }

    pub fn take(&mut self) -> Vec<ModelEvent> {
        std::mem::take(&mut self.events)
    }

    /// `model` is the one that answers.
    pub fn start(&mut self, model: Option<&str>, id: Option<&str>) {
        if !std::mem::replace(&mut self.started, true) {
            // It is kept with every call, and a server can write anything there.
            let id = self.id.take().or_else(|| id.map(str::to_owned));
            let id = id.map(|id| id.chars().take(LONGEST_ID).collect());
            self.events.push(ModelEvent::Start { model: model.map(str::to_owned), id });
        }
    }

    pub fn text(&mut self, text: &str) {
        let text = self.text_halves.join(text, self.halves);
        if !text.is_empty() {
            self.has_text = true;
            self.events.push(ModelEvent::TextDelta { text: text.into_owned() });
        }
    }

    /// An empty text block, which counts when it stands between two signed ones.
    pub fn empty_text(&mut self) {
        self.events.push(ModelEvent::TextDelta { text: String::new() });
    }

    pub fn reasoning(&mut self, text: &str) {
        let text = self.reasoning_halves.join(text, self.halves);
        if !text.is_empty() {
            self.events.push(ModelEvent::ReasoningDelta { text: text.into_owned() });
        }
    }

    /// Ends a block of reasoning. `fields` are what the encoder of this form needs back.
    pub fn end_reasoning(&mut self, fields: Value) {
        let value = self.origin.mark(fields);
        self.events.push(ModelEvent::ReasoningOpaque { value });
    }

    /// Returns the number of the call and the id it goes by from now on.
    pub fn start_call(&mut self, id: &str, name: &str) -> (usize, String) {
        self.end_closed_calls();
        let index = self.calls.len();
        let id = self.unique(id, index);
        self.calls.push(Call {
            arguments: String::new(),
            halves: Halves::default(),
            closed: false,
            ended: false,
        });
        let name = self.names.receive(name);
        self.events.push(ModelEvent::ToolCallStart { index, id: id.clone(), name });
        (index, id)
    }

    /// Some servers give no id, or the same one twice, and a result must find its call.
    fn unique(&mut self, id: &str, index: usize) -> String {
        let id = match id.trim() {
            "" => {
                let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
                format!("call_{:x}_{index}", now.unwrap_or_default().as_nanos())
            }
            id => id.to_owned(),
        };
        let mut unique = id.clone();
        let mut count = 1;
        while !self.ids.insert(unique.clone()) {
            count += 1;
            unique = format!("{id}_{count}");
        }
        unique
    }

    pub fn call_arguments(&mut self, index: usize, piece: &str) {
        let Some(call) = self.calls.get_mut(index) else { return };
        let piece = call.halves.join(piece, self.halves);
        // Some servers send the whole once more at the end. That can be told only when what we
        // have is complete: `{"filter":` and then `{"filter":1}}` is one object inside another.
        let repeated = piece.starts_with('{') && piece == call.arguments && is_json(&call.arguments);
        if piece.is_empty() || repeated {
            return;
        }
        call.arguments.push_str(&piece);
        self.events.push(ModelEvent::ToolCallDelta { index, arguments: piece.into_owned() });
    }

    pub fn arguments(&self, index: usize) -> &str {
        self.calls.get(index).map_or("", |call| &call.arguments)
    }

    /// The provider closed this call. Its end is told once something comes after it: the last
    /// call of an answer that hit a limit can be closed and still be cut.
    pub fn close_call(&mut self, index: usize) {
        if let Some(call) = self.calls.get_mut(index) {
            call.closed = true;
        }
    }

    fn end_closed_calls(&mut self) {
        for (index, call) in self.calls.iter_mut().enumerate().filter(|(_, call)| call.closed && !call.ended)
        {
            call.ended = true;
            self.events.push(ModelEvent::ToolCallEnd { index });
        }
    }

    /// Providers send running totals, so the last one counts.
    pub fn usage(&mut self, usage: Usage) {
        self.usage = Some(usage);
    }

    pub fn last_usage(&self) -> Usage {
        self.usage.unwrap_or_default()
    }

    /// Dollars, as the provider charges them.
    pub fn reported_cost(&mut self, usd: f64) {
        if usd.is_finite() && usd >= 0.0 {
            self.reported = Some(usd);
        }
    }

    /// The credits of a plan that the provider took for it.
    pub fn paid(&mut self, paid: PaidInCredits) {
        self.paid = Some(paid);
    }

    pub fn notice(&mut self, text: &str) {
        if !self.notices.iter().any(|known| known == text) {
            self.notices.push(text.to_owned());
        }
    }

    /// Why the model stopped, in the provider's word. The first one counts.
    pub fn finish(&mut self, word: &str) -> Result<(), Trouble> {
        if self.finish.is_some() || word.is_empty() {
            return Ok(());
        }
        let reason = match word {
            "stop" | "end_turn" | "stop_sequence" | "eos" | "completed" | "tool_calls" | "tool_use"
            | "function_call" => {
                // The word and the content disagree sometimes. The content is right.
                if self.calls.is_empty() { FinishReason::Stop } else { FinishReason::ToolCalls }
            }
            "length" | "max_tokens" | "max_output_tokens" => FinishReason::Length,
            "content_filter" | "refusal" | "sensitive" | "safety" | "recitation" => {
                FinishReason::ContentFilter
            }
            "model_context_window_exceeded" => {
                let message = "The conversation no longer fits into the context of this model.".to_owned();
                return Err(Trouble::Sorted(ModelError::ContextTooLong { message }));
            }
            "schema_enforcement_failed" => {
                return Err(unavailable("The answer did not match the schema, so nothing of it was used."));
            }
            "error"
            | "network_error"
            | "insufficient_system_resource"
            | "aborted"
            | "cancelled"
            | "failed" => {
                return Err(unavailable(&format!("The provider broke the answer off ({word}).")));
            }
            other => {
                let word: String = other.chars().filter(|c| !c.is_control()).take(60).collect();
                return Err(unavailable(&format!("The answer ended for a reason we don't know: {word}.")));
            }
        };
        self.finish = Some(reason);
        self.end_calls(reason);
        Ok(())
    }

    fn end_calls(&mut self, reason: FinishReason) {
        let last = self.calls.len().saturating_sub(1);
        for (index, call) in self.calls.iter_mut().enumerate().filter(|(_, call)| !call.ended) {
            let whole = match reason {
                FinishReason::Stop | FinishReason::ToolCalls => true,
                // The last one is where the cut is, even if it happens to be valid JSON.
                FinishReason::Length => index != last && (call.closed || is_json(&call.arguments)),
                FinishReason::ContentFilter | FinishReason::Unknown => false,
            };
            if whole {
                call.ended = true;
                self.events.push(ModelEvent::ToolCallEnd { index });
            }
        }
    }

    /// Neither words nor a call came so far.
    pub fn is_empty(&self) -> bool {
        self.calls.is_empty() && !self.has_text
    }

    pub fn has_finished(&self) -> bool {
        self.finish.is_some()
    }

    /// Tokens were counted. Servers that charge nothing send no more than this.
    pub fn has_usage(&self) -> bool {
        self.usage.is_some()
    }

    pub fn has_price(&self) -> bool {
        self.reported.is_some()
    }

    /// The stream is over. False when it was cut off: then there is no `Finish`, but what the
    /// answer cost so far is still told.
    pub fn close(&mut self) -> bool {
        if let Some(rest) = self.text_halves.finish() {
            self.events.push(ModelEvent::TextDelta { text: rest.to_owned() });
        }
        if let Some(usage) = self.usage.take() {
            let cost = match self.reported.take().filter(|_| !self.own_prices) {
                Some(usd) => Some(Cost { paid: self.paid, ..Cost::reported(usd) }),
                // Nobody was asked for nothing: this server doesn't count, and the engine guesses.
                None if usage.input == 0 => None,
                // A price of the person's own says what it is worth, and not who paid for it.
                None => self.prices.as_ref().map(|prices| Cost { paid: self.paid, ..prices.cost(&usage) }),
            };
            self.events.push(ModelEvent::Usage { usage, cost });
        } else if let Some(usd) = self.reported.take() {
            let cost = Some(Cost { paid: self.paid, ..Cost::reported(usd) });
            self.events.push(ModelEvent::Usage { usage: Usage::default(), cost });
        }
        self.events.extend(self.notices.drain(..).map(|text| ModelEvent::Notice { text }));
        match self.finish {
            Some(reason) => {
                self.events.push(ModelEvent::Finish { reason });
                true
            }
            None => false,
        }
    }

    /// Marks something that belongs to a call and must go back with it.
    pub fn attach_to_call(&mut self, id: &str, name: &str, value: &Value) {
        self.end_reasoning(json!({"call": id, name: value}));
    }
}

fn is_json(text: &str) -> bool {
    serde_json::from_str::<serde::de::IgnoredAny>(text).is_ok()
}

fn unavailable(message: &str) -> Trouble {
    Trouble::Sorted(ModelError::Unavailable { message: message.to_owned(), retry_after: None, status: None })
}
