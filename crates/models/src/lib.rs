//! Everything Blink Code knows about language models and how to reach them.
//!
//! - [`Client`]: the `ModelClient` for one endpoint. One for all sessions is enough.
//! - [`Fallback`]: a client, and others that answer when its model can't.
//! - [`Endpoint`]: where models are and how to sign in there. Blink's gateway is the default.
//! - [`Client::decide`]: yes-or-no questions about a text, answered with probabilities.
//! - [`Profile`]: what a model family wants, one data file per family.
//! - [`Catalog`]: the models of an endpoint, their sizes and [`Prices`].

mod catalog;
mod client;
mod decision;
mod endpoint;
mod estimate;
mod failure;
mod fallback;
mod history;
mod json;
mod names;
mod price;
mod profile;
mod reading;
mod sse;
mod wire;

pub use catalog::{Catalog, CatalogError, GUESSED_WINDOW, ModelInfo};
pub use client::{Client, ClientOptions, Variables};
pub use decision::{Answer, Decided, DecisionRequest, Question};
pub use endpoint::{Dialect, Endpoint, Format, Key, ReasoningStyle};
pub use estimate::{estimate_message, estimate_part, estimate_picture, estimate_request, estimate_tokens};
pub use fallback::Fallback;
pub use price::{Prices, Rates, Tier};
pub use profile::{ChosenEffort, EditForm, Efforts, Profile, Replay, Temperature, Thinking};
pub use reading::{decode, decode_pieces};
pub use sse::{EventTooLarge, MAX_EVENT_BYTES, SseEvent, SseReader};
