//! Sessions that go on without a terminal. Each has a process of its own, and there is no service
//! that always runs.
//!
//! - [`Audience`]: several screens for one session, and joining in the middle of an answer.
//! - `door`: the socket of a session, and who may come in.
//! - `detach`: starting a process that outlives the terminal.
//!
//! - `serve` and `connection`: what is said over the socket, from both sides.
//!
//! All but the first are for Unix so far.

mod audience;
#[cfg(unix)]
mod connection;
#[cfg(unix)]
pub mod detach;
#[cfg(unix)]
pub mod door;
#[cfg(unix)]
mod family;
#[cfg(unix)]
mod lines;
#[cfg(unix)]
mod serve;

pub use audience::{Audience, Joined, Question};
#[cfg(unix)]
pub use connection::{Connection, Heard, Neighbor, ask};
#[cfg(unix)]
pub use serve::{Answer, Behind, Guest, serve};
