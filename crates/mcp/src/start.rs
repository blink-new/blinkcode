//! Asking `config` before each start of something that belongs to a server.

use std::{fmt, sync::Arc};

use blinkcode_config::{Cleared, HeldBack};

use crate::{ServerEntry, Settings, connection::Failure};

/// Why a server may not start now.
#[derive(Debug, Clone, PartialEq)]
pub enum Refusal {
    /// Something it runs is new or changed since the person's yes.
    Held(Box<HeldBack>),
    /// For the person: what is wrong, and what to do.
    Other(String),
}

impl From<Box<HeldBack>> for Refusal {
    fn from(question: Box<HeldBack>) -> Self {
        Self::Held(question)
    }
}

impl From<String> for Refusal {
    fn from(reason: String) -> Self {
        Self::Other(reason)
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Held(_) => f.write_str(
                "something it runs is new or changed since the last yes, and the person has to look at it first",
            ),
            Self::Other(reason) => f.write_str(reason),
        }
    }
}

/// Asks for one server. Each start needs its own answer.
pub(crate) struct Gatekeeper {
    settings: Arc<dyn Settings>,
    entry: Arc<ServerEntry>,
}

impl Gatekeeper {
    pub(crate) fn new(settings: &Arc<dyn Settings>, entry: &ServerEntry) -> Self {
        Self { settings: Arc::clone(settings), entry: Arc::new(entry.clone()) }
    }

    pub(crate) async fn clear(&self) -> Result<Cleared, Failure> {
        let (settings, entry) = (Arc::clone(&self.settings), Arc::clone(&self.entry));
        // It reads files, and some are large.
        match tokio::task::spawn_blocking(move || settings.clear_to_start(&entry)).await {
            Ok(answer) => answer.map_err(Failure::from),
            Err(_) => Err("the files it runs could not be checked".to_owned().into()),
        }
    }
}
