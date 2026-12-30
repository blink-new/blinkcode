//! Asking `config` before each start of something that belongs to a server.

use std::sync::Arc;

use blinkcode_config::Cleared;

use crate::{ServerEntry, Settings, connection::Failure};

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
