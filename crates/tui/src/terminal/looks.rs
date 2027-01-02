//! Whether somebody has the list of models open, for the thread that fetches it. At an empty prompt that one sleeps, and
//! costs nothing.

use std::{
    sync::{Condvar, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

/// Why [`Looks::wait`] has ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LookedAt {
    /// Somebody has opened the list.
    Opened,
    /// It is still open after that time.
    StillOpen,
    /// The window is gone, and nobody needs the list any more.
    Over,
}

/// Shared by the window and the thread.
#[derive(Default)]
pub struct Looks {
    now: Mutex<Now>,
    changed: Condvar,
}

#[derive(Default)]
struct Now {
    is_open: bool,
    /// How often it was opened.
    openings: u64,
    /// The window is gone.
    is_over: bool,
}

impl Looks {
    /// Waits until the list is opened once more, or for so long while it stays open. Without a time only an opening
    /// counts.
    pub fn wait(&self, again_in: Option<Duration>) -> LookedAt {
        let (begun, mut now) = (Instant::now(), self.lock());
        let seen = now.openings;
        loop {
            if now.is_over {
                return LookedAt::Over;
            }
            if now.openings != seen {
                return LookedAt::Opened;
            }
            now = match again_in.filter(|_| now.is_open) {
                Some(pause) => {
                    let left = pause.saturating_sub(begun.elapsed());
                    if left.is_zero() {
                        return LookedAt::StillOpen;
                    }
                    self.changed.wait_timeout(now, left).unwrap_or_else(PoisonError::into_inner).0
                }
                None => self.changed.wait(now).unwrap_or_else(PoisonError::into_inner),
            };
        }
    }

    pub(super) fn set(&self, is_open: bool) {
        let mut now = self.lock();
        if now.is_open != is_open {
            now.is_open = is_open;
            now.openings += u64::from(is_open);
            self.changed.notify_all();
        }
    }

    pub(super) fn end(&self) {
        self.lock().is_over = true;
        self.changed.notify_all();
    }

    fn lock(&self) -> MutexGuard<'_, Now> {
        self.now.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use std::{sync::Arc, thread};

    use super::*;

    #[test]
    fn only_an_open_list_is_asked_for_again() {
        let looks = Arc::new(Looks::default());
        let wait = |again_in| {
            let looks = Arc::clone(&looks);
            thread::spawn(move || looks.wait(again_in))
        };
        // Closed: the time doesn't count, and an opening does.
        let closed = wait(Some(Duration::ZERO));
        thread::yield_now();
        looks.set(true);
        assert_ne!(closed.join().unwrap(), LookedAt::Over);
        // Open: the time counts, and it being open already is no opening.
        assert_eq!(wait(Some(Duration::ZERO)).join().unwrap(), LookedAt::StillOpen);
        let open = wait(None);
        looks.end();
        assert_eq!(open.join().unwrap(), LookedAt::Over);
        assert_eq!(wait(Some(Duration::from_secs(600))).join().unwrap(), LookedAt::Over);
    }
}
