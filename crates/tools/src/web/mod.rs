//! Pages and searches on the web.

mod fetch;
mod page;
mod search;

pub use fetch::WebFetch;
pub use search::{BlinkSearch, WebSearch, searches_of_this_person};
