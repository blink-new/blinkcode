//! The secrets of the session on the screen. A value goes from the hidden field to the session by a call, and is in
//! nothing that is kept, logged or sent.

use std::sync::{Arc, Mutex, PoisonError, Weak};

use blinkcode_config::find_secrets;
use blinkcode_engine::{GivenSecret, SecretInfo, Session};
use blinkcode_protocol::{Keep, Secret};
use blinkcode_tools::secret_name_problem;
use blinkcode_tui::{AllowedCommand, FindsKeys, HeldSecret};
use tokio::runtime::Handle;

use super::folder;
use crate::session::SCREEN_ASKS;

/// It doesn't keep a session alive that is over.
type Running = (Weak<Session>, Handle);

/// Empty until a session has started.
#[derive(Clone, Default)]
pub struct Secrets(Arc<Mutex<Option<Running>>>);

impl Secrets {
    /// This session is on the screen now.
    pub fn are_in(&self, session: &Arc<Session>) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) =
            Some((Arc::downgrade(session), Handle::current()));
    }

    fn session(&self) -> Result<(Arc<Session>, Handle), String> {
        let now = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let (session, runtime) = now.as_ref().ok_or("The session hasn't started yet")?;
        Ok((session.upgrade().ok_or("The session is over")?, runtime.clone()))
    }

    /// The answer to a card. An error is a sentence for the person, and then the session still waits.
    pub fn give(&self, request_id: &str, given: Option<(Secret, Keep)>) -> Result<(), String> {
        let (session, _) = self.session()?;
        let given = given.map(|(value, keep)| GivenSecret::new(value, keep)).transpose()?;
        session.give_secret(request_id, given);
        Ok(())
    }

    /// One that stood in a prompt. The calls below wait for a disk or a keychain, so they are for a thread beside
    /// the screen.
    pub fn add(&self, name: &str, value: Secret) -> Result<(), String> {
        if secret_name_problem(name).is_some() {
            return Err(format!(
                "${name} means something to other programs, so no secret can have this name"
            ));
        }
        let (session, runtime) = self.session()?;
        let given = GivenSecret::new(value, Keep::Session)?;
        runtime.block_on(session.add_secret(name, given)).map_or(Ok(()), Err)
    }

    pub fn list(&self) -> Result<Vec<HeldSecret>, String> {
        let (session, runtime) = self.session()?;
        Ok(runtime.block_on(session.secrets())?.into_iter().map(shown).collect())
    }

    pub fn forget(&self, name: &str) -> Result<(), String> {
        let (session, runtime) = self.session()?;
        runtime.block_on(session.forget_secret(name))
    }
}

/// A key in a prompt can go out as a name only where the agent can use a secret by its name.
pub fn finds_keys() -> FindsKeys {
    if SCREEN_ASKS { find_secrets } else { |_| Vec::new() }
}

fn shown(secret: SecretInfo) -> HeldSecret {
    let allowed = secret.allowed.into_iter().map(|allowed| AllowedCommand {
        reach: allowed.reach(),
        folder: folder::name(&allowed.cwd),
        command: allowed.command,
    });
    HeldSecret { name: secret.name, keep: secret.keep, allowed: allowed.collect() }
}
