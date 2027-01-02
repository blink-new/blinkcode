//! Whether the person is at this terminal. Whoever is here is not saving a file in an editor.

use std::{
    sync::{Mutex, PoisonError},
    time::Instant,
};

use tokio::sync::Notify;

/// The one terminal this program has.
pub static TERMINAL: Presence = Presence::new();

/// Since when the terminal has been in front. `None` when it isn't, or when it never said.
pub struct Presence {
    since: Mutex<Option<Instant>>,
    came: Notify,
}

impl Presence {
    const fn new() -> Self {
        Self { since: Mutex::new(None), came: Notify::const_new() }
    }

    /// Ends when the person comes back to this terminal, or begins to type after a while.
    pub async fn came(&self) {
        self.came.notified().await;
    }

    /// Says nothing about where the person was meanwhile.
    pub fn is_used_again(&self) {
        self.came.notify_one();
    }

    pub fn set(&self, is_in_front: bool) {
        let mut since = self.since.lock().unwrap_or_else(PoisonError::into_inner);
        if is_in_front && since.is_none() {
            self.came.notify_one();
        }
        *since = is_in_front.then(|| since.unwrap_or_else(Instant::now));
    }

    /// In front from that moment until now, without a break.
    pub fn was_in_front_since(&self, moment: Instant) -> bool {
        self.since.lock().unwrap_or_else(PoisonError::into_inner).is_some_and(|since| since <= moment)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_look_away_counts() {
        let presence = Presence::new();
        let before = Instant::now();
        assert!(!presence.was_in_front_since(before), "nothing is known yet");
        presence.set(true);
        assert!(!presence.was_in_front_since(before));
        let later = Instant::now();
        presence.set(true);
        assert!(presence.was_in_front_since(later));
        presence.set(false);
        presence.set(true);
        assert!(!presence.was_in_front_since(later));
    }
}
