//! The Blink account, shared with the `blink` CLI and Blink Cloud.
//!
//! - [`choose_key`] finds the key to use and says where it came from and why.
//! - [`Profiles`] reads and writes the file the `blink` CLI also uses.
//! - [`Account`] asks the service: is this key good, which plan, how much money, and what is the
//!   exact next step when something is missing.
//!
//! Nothing here prints. Every error has a message for the person and, where there is one, a
//! [`NextStep`].

mod choose;
mod environment;
mod error;
mod hosts;
mod key;
mod profiles;
mod service;
mod standing;

pub use choose::{ActiveProfile, ChosenKey, KeyRequest, KeySource, NoKey, choose_key};
pub use environment::Environment;
pub use error::{AccountError, Refusal};
pub use hosts::Hosts;
pub use key::{KeyKind, PastedKeyProblem, clean_pasted_key};
pub use profiles::{Profile, Profiles};
pub use service::Account;
pub use standing::{Credits, Dollars, KeyInfo, NextStep, PlanCredits, Standing, WaitFor, Workspace};
