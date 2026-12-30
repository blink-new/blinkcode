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

mod browser;
mod callback;
mod choose;
mod environment;
mod error;
mod hosts;
mod key;
mod keychain;
mod long_secret;
mod profiles;
mod provider_keys;
mod secret_place;
mod service;
mod sign_in;
mod standing;

pub use browser::open_browser;
pub use choose::{ActiveProfile, ChosenKey, KeyRequest, KeySource, NoKey, choose_key};
pub use environment::Environment;
pub use error::{AccountError, Refusal};
pub use hosts::Hosts;
pub use key::{KeyKind, PastedKeyProblem, clean_pasted_key};
pub use keychain::{Keychain, SystemKeychain};
pub use profiles::{Profile, Profiles};
pub use provider_keys::{ProviderKey, ProviderKeyError, ProviderKeySource, ProviderKeys, usual_variable};
pub use secret_place::{Kept, NotKept, SecretPlace, Vault, VaultError};
pub use service::Account;
pub use sign_in::{KeyLife, PasteError, PasteField, Place, SignIn, SignInError, SignInKind, SignedIn};
pub use standing::{Credits, Dollars, KeyInfo, NextStep, PlanCredits, Standing, WaitFor, Workspace};

/// Variables that hold a Blink key. Take them out of the environment of every command that runs
/// for the model, and of every other program we start.
pub const SECRET_VARIABLES: [&str; 3] = ["BLINK_API_KEY", "BLINK_PROJECT_KEY", "BLINKCODE_API_KEY"];
