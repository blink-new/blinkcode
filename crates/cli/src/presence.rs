//! Whether the person is at this terminal. Whoever is here is not saving a file in an editor.

use std::{
    sync::{Mutex, PoisonError},
    time::Instant,
};

/// The one terminal this program has.
pub static TERMINAL: Presence = Presence(Mutex::new(None));

/// Since when the terminal has been in front. `None` when it isn't, or when it never said.
pub struct Presence(Mutex<Option<Instant>>);

impl Presence {
    pub fn set(&self, is_in_front: bool) {
        let mut since = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        *since = is_in_front.then(|| since.unwrap_or_else(Instant::now));
    }

    /// In front from that moment until now, without a break.
    pub fn was_in_front_since(&self, moment: Instant) -> bool {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).is_some_and(|since| since <= moment)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_look_away_counts() {
        let presence = Presence(Mutex::new(None));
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
