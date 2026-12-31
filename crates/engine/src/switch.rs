//! What a person can do with a call while it runs: end it alone, or stop waiting for it.

use std::{
    collections::BTreeMap,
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

/// The switches of everything that runs, by the agent and the id of its call. Some models count
/// these ids from the start in every conversation, so two agents can have the same one.
#[derive(Default)]
pub(crate) struct Switches(Mutex<BTreeMap<Of, Switch>>);

/// `None` is the main agent.
type Of = (Option<String>, String);

/// Takes the switch away when the call is over.
pub(crate) struct Held {
    all: Arc<Switches>,
    of: Of,
    /// Ends the call, and with it nothing else.
    pub stop: CancellationToken,
}

impl Switches {
    pub fn hold(self: &Arc<Self>, agent: Option<&str>, id: &str, stop: CancellationToken) -> Held {
        let switch = Switch { stop: stop.clone(), behind: CancellationToken::new() };
        let of = (agent.map(str::to_owned), id.to_owned());
        lock(&self.0).insert(of.clone(), switch);
        Held { all: Arc::clone(self), of, stop }
    }

    fn of(&self, agent: Option<&str>, id: &str) -> Option<Switch> {
        lock(&self.0).get(&(agent.map(str::to_owned), id.to_owned())).cloned()
    }

    /// False when this agent has no call with this id that runs. Another's is never taken for it.
    pub fn stop(&self, agent: Option<&str>, id: &str) -> bool {
        self.of(agent, id).map(|switch| switch.stop.cancel()).is_some()
    }

    pub fn stop_all(&self) {
        lock(&self.0).values().for_each(|switch| switch.stop.cancel());
    }

    pub fn send_behind(&self, agent: Option<&str>, id: &str) -> bool {
        self.of(agent, id).map(|switch| switch.behind.cancel()).is_some()
    }

    /// Until the call is stopped alone. Never for one that isn't there.
    pub async fn stopped(&self, agent: Option<&str>, id: &str) {
        match self.of(agent, id) {
            Some(switch) => switch.stop.cancelled().await,
            None => pending().await,
        }
    }

    pub async fn sent_behind(&self, agent: Option<&str>, id: &str) {
        match self.of(agent, id) {
            Some(switch) => switch.behind.cancelled().await,
            None => pending().await,
        }
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        lock(&self.all.0).remove(&self.of);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn calls_with_the_same_id_have_switches_of_their_own() {
        let all = Arc::new(Switches::default());
        let [first, second, main] =
            [Some("a1"), Some("a2"), None].map(|agent| all.hold(agent, "0", CancellationToken::new()));
        // One that is over takes only its own away, and nobody else's is taken for it.
        drop(first);
        assert!(!all.stop(Some("a1"), "0") && !all.send_behind(Some("a1"), "0"));
        assert!(all.stop(Some("a2"), "0") && second.stop.is_cancelled() && !main.stop.is_cancelled());
        assert!(all.send_behind(None, "0"));
        all.sent_behind(None, "0").await;
        assert!(all.of(Some("a2"), "0").is_some_and(|switch| !switch.behind.is_cancelled()));
        drop(main);
        assert!(!all.stop(None, "0"), "the main agent has none any more");
    }
}
