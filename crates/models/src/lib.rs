//! Everything Blink Code knows about language models and how to reach them.
//!
//! - [`Endpoint`]: where models are and how to sign in there. Blink's gateway is the default.
//! - [`Profile`]: what a model family wants, one data file per family.
//! - [`Catalog`]: the models of an endpoint, their sizes and [`Prices`].
//! - [`Answer`]: puts the events of a stream together into a message.

mod answer;
mod catalog;
mod endpoint;
mod estimate;
mod json;
mod price;
mod profile;

pub use answer::Answer;
pub use catalog::{Catalog, CatalogError, GUESSED_WINDOW, ModelInfo};
pub use endpoint::{Dialect, Endpoint, Format, Key, ReasoningStyle};
pub use estimate::{estimate_request, estimate_tokens};
pub use price::{Prices, Rates, Tier};
pub use profile::{ChosenEffort, EditForm, Efforts, Profile, Replay, Temperature, Thinking};
