//! Answers permission questions in place of the person, in the mode `auto`.
//!
//! ```text
//! rules and sandbox leave it open ─ Case ▶ decision model ─ nothing raised ▶ runs
//!                                               │ something raised
//!                                               ▼
//!                                          second look ─▶ runs, or stops with a reason
//!                                               │ no clear answer
//!                                               ▼
//!                                             the person
//! ```
//!
//! [`Judge::judge`] takes a [`Case`]: the person's words, the calls so far, the call, and
//! [`Facts`] that the program worked out. It never sees what the agent said or what tools
//! returned. How good it is stands in `docs/auto-mode.md`, measured with the cases in `cases/`.

#![cfg_attr(not(test), deny(clippy::disallowed_methods))]

mod case;
mod count;
mod facts;
mod judge;
mod pen;
mod questions;
mod rules;
mod second;

pub use case::{Call, Case, Own, Said, Shown};
pub use count::Stops;
pub use facts::{Does, Facts, File, Git, Host, Is, Made, Place, Remote, Script, Server};
pub use judge::{First, Judge, Judged, PATIENCE, Ruling, SECOND_PATIENCE, Second, Spent};
pub use questions::{Cutoffs, NAMED, OWN_STOPS, questions};
pub use rules::{RUNS, Rule, STOPS, YES};
pub use second::{Opinion, instructions, really_said};
