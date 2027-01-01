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
    /// An agent waits for its end. Nobody waits for what the person runs.
    is_waited_for: bool,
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
    /// For a call of this agent.
    pub fn hold(self: &Arc<Self>, agent: Option<&str>, id: &str, stop: CancellationToken) -> Held {
        self.hold_as(agent, id, stop, true)
    }

    /// For a command of the person.
    pub fn hold_own(self: &Arc<Self>, id: &str, stop: CancellationToken) -> Held {
        self.hold_as(None, id, stop, false)
    }

    fn hold_as(
        self: &Arc<Self>,
        agent: Option<&str>,
        id: &str,
        stop: CancellationToken,
        is_waited_for: bool,
    ) -> Held {
        let switch = Switch { stop: stop.clone(), behind: CancellationToken::new(), is_waited_for };
        let of = (agent.map(str::to_owned), id.to_owned());
        lock(&self.0).insert(of.clone(), switch);
        Held { all: Arc::clone(self), of, stop }
    }

    fn of(&self, agent: Option<&str>, id: &str) -> Option<Switch> {
        lock(&self.0).get(&(agent.map(str::to_owned), id.to_owned())).cloned()
    }

    /// What the person means by an id: a call of the main agent, else one of any other.
    fn get(&self, id: &str) -> Option<Switch> {
        lock(&self.0).iter().find(|((_, call), _)| call == id).map(|(_, switch)| switch.clone())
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

    /// Nobody waits any longer for the calls of this agent, as far as they can go on alone.
    pub fn send_all_behind(&self, agent: Option<&str>) {
        let all = lock(&self.0);
        let its = all.iter().filter(|((of, _), switch)| of.as_deref() == agent && switch.is_waited_for);
        its.for_each(|(_, switch)| switch.behind.cancel());
    }

    /// Nobody waits any longer for this call of this agent.
    pub fn send_one_behind(&self, agent: Option<&str>, id: &str) {
        if let Some(switch) = self.of(agent, id) {
            switch.behind.cancel();
        }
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

    #[test]
    fn calls_with_the_same_id_have_switches_of_their_own() {
        let all = Arc::new(Switches::default());
        let first = all.hold(Some("a1"), "0", CancellationToken::new());
        let second = all.hold(Some("a2"), "0", CancellationToken::new());
        // One that is over takes only its own away.
        drop(first);
        assert!(all.stop("0") && second.stop.is_cancelled());
        // The person means what they see: the call of the main agent.
        let agent = all.hold(Some("a3"), "1", CancellationToken::new());
        let main = all.hold(None, "1", CancellationToken::new());
        assert!(all.stop("1") && main.stop.is_cancelled() && !agent.stop.is_cancelled());
        drop((second, agent, main));
        assert!(!all.stop("0") && !all.stop("1"));
    }

    #[test]
    fn only_what_an_agent_waits_for_goes_behind() {
        let all = Arc::new(Switches::default());
        let ours = all.hold(None, "0", CancellationToken::new());
        let other = all.hold(Some("a1"), "0", CancellationToken::new());
        let own = all.hold_own("own1", CancellationToken::new());
        all.send_all_behind(None);
        let is_behind = |agent, id: &str| all.of(agent, id).unwrap().behind.is_cancelled();
        assert!(is_behind(None, "0") && !is_behind(Some("a1"), "0") && !is_behind(None, "own1"));
        drop((ours, other, own));
    }
}
