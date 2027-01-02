//! The Blink account, shared with the `blink` CLI and Blink Cloud.
//!
//! - [`choose_key`] finds the key to use and says where it came from and why.
//! - [`Profiles`] reads and writes the file the `blink` CLI also uses.
//! - [`Account::sign_in`] signs a person in with the browser, here or on another machine.
//! - [`ProviderKeys`] finds the keys of other providers.
//! - [`SecretPlace`] keeps other secrets, such as sign-ins of MCP servers.
//! - [`Account`] asks the service: is this key good, which plan, how much money, and what is the
//!   exact next step when something is missing.
//!
//! Nothing here prints. Every error has a message for the person and, where there is one, a
//! [`NextStep`].

#![cfg_attr(not(test), deny(clippy::disallowed_methods))]

mod browser;
mod callback;
mod choose;
mod environment;
mod error;
mod hosts;
mod key;
mod keychain;
#[cfg(not(target_os = "macos"))]
mod keychain_cause;
mod long_secret;
mod profiles;
mod provider_keys;
mod secret_place;
#[cfg(target_os = "macos")]
mod security_tool;
mod service;
mod sign_in;
mod stand_in;
mod standing;

pub use browser::open_browser;
pub use choose::{ActiveProfile, ChosenKey, KeyRequest, KeySource, NoKey, choose_key};
pub use environment::Environment;
pub use error::{AccountError, Refusal};
pub use hosts::Hosts;
pub use key::{KeyKind, PastedKeyProblem, clean_pasted_key};
pub use keychain::{Keychain, SystemKeychain};
pub use profiles::{Profile, Profiles};
pub use provider_keys::{
    Looked, ProviderKey, ProviderKeyError, ProviderKeySource, ProviderKeys, Wanted, usual_variable,
};
pub use secret_place::{Kept, NotKept, SecretPlace, Vault, VaultError};
pub use service::Account;
pub use sign_in::{KeyLife, PasteError, PasteField, Place, SignIn, SignInError, SignInKind, SignedIn};
pub use standing::{
    Credits, Dollars, Every, KeyInfo, NextStep, Plan, PlanCredits, Standing, WaitFor, Workspace,
};

pub use blinkcode_config::SECRET_VARIABLES;
