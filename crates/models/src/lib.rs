//! Everything Blink Code knows about language models and how to reach them.
//!
//! - [`Client`]: the `ModelClient` for one endpoint. One for all sessions is enough.
//! - [`Providers`]: several of them in one session.
//! - [`Fallback`]: a client, and others that answer when its model can't.
//! - [`Endpoint`]: where models are and how to sign in there. Blink's gateway is the default.
//! - [`Client::decide`]: yes-or-no questions about a text, answered with probabilities.
//! - [`Profile`]: what a model family wants, one data file per family.
//! - [`look`]: what is behind an address somebody typed.
//! - [`Catalog`]: the models of an endpoint, their sizes and [`Prices`].

#![cfg_attr(not(test), deny(clippy::disallowed_methods))]

mod catalog;
mod client;
mod decision;
mod endpoint;
pub mod estimate;
mod failure;
mod fallback;
mod history;
mod json;
pub mod look;
mod names;
mod own;
mod pictures;
mod price;
mod printed;
mod profile;
mod providers;
mod reading;
mod short;
mod sse;
mod wire;

pub use catalog::{Asked, Catalog, CatalogError, GUESSED_WINDOW, ModelInfo};
pub use client::{ASKS_BEHIND, Client, ClientOptions, Prints, Variables, ZeroRetention};
pub use decision::{Answer, Decided, DecisionRequest, Question};
pub use endpoint::{Dialect, Endpoint, Format, Key, Marks, ReasoningStyle, is_passed_on};
pub use estimate::{estimate_message, estimate_request, estimate_tokens, estimate_tool};
pub use fallback::Fallback;
pub use own::Own;
pub use price::{Prices, Rates, Tier};
pub use printed::{PrintedKey, Renews};
pub use profile::{ChosenEffort, EditForm, Efforts, Profile, Replay, Temperature, Thinking};
pub use providers::Providers;
pub use reading::{decode, decode_pieces};
pub use short::{RECOMMENDED, full_name, short_names};
pub use sse::{EventTooLarge, MAX_EVENT_BYTES, SseEvent, SseReader};
