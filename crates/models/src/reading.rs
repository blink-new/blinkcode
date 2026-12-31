//! From the bytes of an answer to events, without a network in between.

use std::collections::VecDeque;

use blinkcode_api::ModelError;
use blinkcode_protocol::{Masker, ModelEvent, Usage};
use serde_json::Value;

use crate::{
    Format, Prices, Profile,
    failure::{Place, is_failure},
    history::Origin,
    json,
    names::Names,
    sse::{SseEvent, SseReader},
    wire::{Decoder, Emitter, Trouble, decoder},
};

pub(crate) type Item = Result<ModelEvent, ModelError>;

/// Reads one answer. Feed it bytes in any pieces, take events out.
pub(crate) struct Reading {
    events: SseReader,
    decoder: Box<dyn Decoder>,
    to: Emitter,
    place: Place,
    pub ready: VecDeque<Item>,
    /// Nothing more comes out of it.
    pub over: bool,
    /// See the field of [`crate::Dialect`].
    pub ends_without_reason: bool,
}

impl Reading {
    pub fn new(format: Format, profile: &Profile, to: Emitter, place: Place) -> Self {
        Self {
            events: SseReader::default(),
            decoder: decoder(format, profile),
            to,
            place,
            ready: VecDeque::new(),
            over: false,
            ends_without_reason: false,
        }
    }

    pub fn feed(&mut self, bytes: &[u8]) {
        let mut events = Vec::new();
        let fits = self.events.push(bytes, &mut events);
        for event in events {
            if self.over {
                return;
            }
            self.read(&event);
        }
        if let Err(error) = fits {
            self.stop(Some(self.place.interrupted(&error.to_string())));
        }
    }

    /// The body has ended, properly or with an error.
    pub fn end(&mut self, error: Option<ModelError>) {
        if self.over {
            return;
        }
        // The last event may lack the empty line that ends it. If it is only half there, its
        // JSON can't be read, and then the answer was cut.
        if let Some(event) = std::mem::take(&mut self.events).finish()
            && (event.data.trim_ascii() == b"[DONE]" || json::parse(&event.data).is_ok())
        {
            self.read(&event);
        }
        if !self.over {
            self.stop(error);
        }
    }

    /// A whole answer in one piece of JSON, from a server that ignored that we want a stream.
    pub fn whole(&mut self, body: &[u8]) {
        match json::parse(body) {
            Ok((value, _)) if is_failure("", &value) || !value.is_object() => self.fail(&value),
            Ok((value, halves)) => {
                self.to.halves = halves;
                let read = self.decoder.whole(&value, &mut self.to);
                self.after(read);
                let is_silent = self.ready.iter().all(|item| matches!(item, Ok(ModelEvent::Start { .. })));
                if !self.over && is_silent && !self.to.has_finished() {
                    // JSON, but no answer: `{"detail": "…"}` and the like.
                    return self.fail(&value);
                }
                if !self.over {
                    self.stop(None);
                }
            }
            Err(_) => self.stop(Some(self.place.interrupted("it can't be read"))),
        }
    }

    pub fn has_finished(&self) -> bool {
        self.to.has_finished()
    }

    pub fn has_usage(&self) -> bool {
        self.to.has_usage()
    }

    pub fn has_price(&self) -> bool {
        self.to.has_price()
    }

    fn read(&mut self, event: &SseEvent) {
        let data = event.data.trim_ascii();
        if data.is_empty() {
            return;
        }
        if data == b"[DONE]" {
            return self.stop(None);
        }
        let (value, halves) = match json::parse(data) {
            Ok(read) => read,
            // Events with a name of their own are for somebody else, whatever is in them.
            Err(_) if !is_ours(&event.name) => return,
            Err(_) if event.name == "error" => {
                (Value::String(String::from_utf8_lossy(data).into_owned()), false)
            }
            Err(_) => return self.stop(Some(self.place.interrupted("a piece of it can't be read"))),
        };
        if is_failure(&event.name, &value) {
            // Behind a proper end it changes nothing any more.
            return if self.to.has_finished() { self.stop(None) } else { self.fail(&value) };
        }
        self.to.halves = halves;
        let read = self.decoder.event(&value, &mut self.to);
        self.after(read);
        if self.to.done && !self.over {
            self.stop(None);
        }
    }

    fn after(&mut self, read: Result<(), Trouble>) {
        self.ready.extend(self.to.take().into_iter().map(Ok));
        match read {
            Ok(()) => {}
            Err(Trouble::Said(value)) => self.fail(&value),
            Err(Trouble::Sorted(error)) => self.stop(Some(error)),
        }
    }

    fn fail(&mut self, value: &Value) {
        self.stop(Some(self.place.failed_inside(value)));
    }

    /// The model's own reason to stop makes an answer complete. What goes wrong after it, a
    /// lost line or a missing `[DONE]`, can cost us the price and never the answer: asking
    /// again would be paid twice, and forever at a server that never sends the mark.
    ///
    /// Without that reason the answer was cut off, also when nothing reported an error.
    fn stop(&mut self, error: Option<ModelError>) {
        self.over = true;
        if error.is_none() && self.ends_without_reason && !self.to.is_empty() {
            // The word can't be wrong, and a finish that is there already stays.
            self.to.finish("stop").ok();
        }
        let finished = self.to.close();
        self.ready.extend(self.to.take().into_iter().map(Ok));
        if !finished {
            let cut = || self.place.interrupted("the stream ended early");
            self.ready.push_back(Err(error.unwrap_or_else(cut)));
        }
    }
}

/// Whether an event of this name holds a piece of the answer in one of the three forms.
fn is_ours(name: &str) -> bool {
    matches!(name, "" | "message" | "error")
        || ["message_", "content_block_", "response."].iter().any(|start| name.starts_with(start))
}

/// Reads a recorded answer, as [`crate::Client`] would have read it live. For tests, for
/// replaying a session, and for finding out what a provider really sent.
pub fn decode(format: Format, model: &str, prices: Option<Prices>, bytes: &[u8]) -> Vec<Item> {
    decode_pieces(format, model, prices, std::iter::once(bytes))
}

/// Like [`decode`], with the bytes in the pieces they came in.
pub fn decode_pieces<'a>(
    format: Format,
    model: &str,
    prices: Option<Prices>,
    pieces: impl IntoIterator<Item = &'a [u8]>,
) -> Vec<Item> {
    let origin = Origin { endpoint: "recorded".into(), account: None, model: model.to_owned(), format };
    let place = Place {
        provider: "the provider".into(),
        url: String::new(),
        model: model.to_owned(),
        sign_in: String::new(),
        start: None,
        masker: Masker::default(),
    };
    let to = Emitter::new(origin, Names::default(), prices, None);
    let mut reading = Reading::new(format, &Profile::of(model), to, place);
    pieces.into_iter().for_each(|piece| reading.feed(piece));
    reading.end(None);
    reading.ready.into()
}

/// Whether a server read far less than it was sent, as Ollama does when its window is small.
pub(crate) fn was_cut(estimate: u64, usage: &Usage) -> bool {
    usage.input > 0 && estimate > 4_000 && usage.input.saturating_mul(2) < estimate
}
