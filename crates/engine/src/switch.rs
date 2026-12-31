//! What a person can do with a call while it runs: end it alone, or stop waiting for it.

use std::{
    collections::HashMap,
    future::pending,
    sync::{Arc, Mutex},
};

use tokio_util::sync::CancellationToken;

use crate::lock;

#[derive(Clone)]
struct Switch {
    stop: CancellationToken,
    behind: CancellationToken,
}

/// The switches of everything that runs, by the id of its call.
#[derive(Default)]
pub(crate) struct Switches(Mutex<HashMap<String, Switch>>);

/// Takes the switch away when the call is over.
pub(crate) struct Held {
    all: Arc<Switches>,
    id: String,
    /// Ends the call, and with it nothing else.
    pub stop: CancellationToken,
}

impl Switches {
    pub fn hold(self: &Arc<Self>, id: &str, stop: CancellationToken) -> Held {
        let switch = Switch { stop: stop.clone(), behind: CancellationToken::new() };
        lock(&self.0).insert(id.to_owned(), switch);
        Held { all: Arc::clone(self), id: id.to_owned(), stop }
    }

    fn get(&self, id: &str) -> Option<Switch> {
        lock(&self.0).get(id).cloned()
    }

    /// False when nothing with this id runs.
    pub fn stop(&self, id: &str) -> bool {
        self.get(id).map(|switch| switch.stop.cancel()).is_some()
    }

    pub fn stop_all(&self) {
        lock(&self.0).values().for_each(|switch| switch.stop.cancel());
    }

    pub fn send_behind(&self, id: &str) -> bool {
        self.get(id).map(|switch| switch.behind.cancel()).is_some()
    }

    /// Until the call is stopped alone. Never for one that isn't there.
    pub async fn stopped(&self, id: &str) {
        match self.get(id) {
            Some(switch) => switch.stop.cancelled().await,
            None => pending().await,
        }
    }

    pub async fn sent_behind(&self, id: &str) {
        match self.get(id) {
            Some(switch) => switch.behind.cancelled().await,
            None => pending().await,
        }
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        lock(&self.all.0).remove(&self.id);
    }
}
