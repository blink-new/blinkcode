//! Which commands may run beside one that has a secret.
//!
//! The system lets every program of a person read the variables of another one. On Linux the
//! sandbox stands in between: each command there has a list of processes of its own. On macOS
//! nothing does, not even the strictest sandbox.

use std::sync::{Arc, Mutex};

use crate::tool::lock;

#[derive(Default)]
struct Count {
    with_secret: usize,
    can_look: usize,
}

/// All commands of a session, for all its agents.
#[derive(Default)]
pub struct Beside(Arc<Mutex<Count>>);

/// Held as long as the command runs.
pub struct Place {
    count: Arc<Mutex<Count>>,
    has_secret: bool,
    can_look: bool,
}

/// Whether a command could read the variables of another one.
pub fn can_look(is_confined: bool) -> bool {
    cfg!(target_os = "macos") || !is_confined
}

impl Beside {
    /// `None` when somebody could look who must not.
    pub fn enter(&self, has_secret: bool, can_look: bool) -> Option<Place> {
        let mut count = lock(&self.0);
        if (has_secret && count.can_look > 0) || (can_look && count.with_secret > 0) {
            return None;
        }
        count.with_secret += usize::from(has_secret);
        count.can_look += usize::from(can_look);
        Some(Place { count: Arc::clone(&self.0), has_secret, can_look })
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let mut count = lock(&self.count);
        count.with_secret -= usize::from(self.has_secret);
        count.can_look -= usize::from(self.can_look);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nobody_who_can_look_is_beside_a_secret() {
        let beside = Beside::default();
        let (plain, looker) = (beside.enter(false, false), beside.enter(false, true));
        assert!(plain.is_some() && looker.is_some() && beside.enter(false, true).is_some());
        assert!(beside.enter(true, false).is_none() && beside.enter(true, true).is_none());
        drop(looker);
        let secrets = [beside.enter(true, false), beside.enter(true, false)];
        assert!(secrets.iter().all(Option::is_some), "two that can't look");
        assert!(beside.enter(false, false).is_some() && beside.enter(false, true).is_none());
        drop(secrets);
        let alone = beside.enter(true, true);
        assert!(alone.is_some() && beside.enter(true, true).is_none());
        drop(alone);
        assert!(beside.enter(false, true).is_some());
    }
}
