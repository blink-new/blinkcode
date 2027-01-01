//! When a question takes an answer: it has stood whole on the terminal for a while, nothing was
//! pressed meanwhile, and nothing that was pressed is still on its way to us. Whoever presses a key
//! after that has had the time to read.

/// Shorter pauses happen between two words of somebody who types.
pub const QUIET_MS: u64 = 500;
/// Who was in the middle of a sentence thinks for longer than that, and goes on with `2 files`. After this long
/// they have seen that something else stands where they were writing.
pub const WRITING_MS: u64 = 2_000;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Quiet {
    /// When it was first shown whole, or the last key that was no answer.
    since: Option<u64>,
    /// Never set by a clock alone: [`Self::settle`] says why.
    is_armed: bool,
}

impl Quiet {
    /// It is on the terminal. Only the first time counts.
    pub fn shown(&mut self, now: u64) {
        self.since.get_or_insert(now);
    }

    /// Something new is on the terminal, or a key came that was no answer. The time begins again.
    pub fn begin_again(&mut self, now: u64) {
        if self.since.is_some() {
            *self = Self { since: Some(now), is_armed: false };
        }
    }

    /// To be called only when no key is on its way, wherever: a program that stood still for a while
    /// would otherwise take a key from before the standstill for an answer.
    pub fn settle(&mut self, now: u64) {
        self.is_armed |= self.arms_at().is_some_and(|at| at <= now);
    }

    pub fn is_armed(&self) -> bool {
        self.is_armed
    }

    /// Since when it is on the terminal and nothing was pressed.
    pub fn since(&self) -> Option<u64> {
        self.since
    }

    /// It has been on the terminal, for however short a time.
    pub fn was_shown(&self) -> bool {
        self.since.is_some()
    }

    /// When it can take an answer, if nothing is pressed before. `None` once it does.
    pub fn arms_at(&self) -> Option<u64> {
        self.since.filter(|_| !self.is_armed).map(|since| since + QUIET_MS)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// TUI-259
    #[test]
    fn time_alone_arms_nothing() {
        let mut quiet = Quiet::default();
        quiet.settle(100_000);
        assert!(!quiet.is_armed() && quiet.arms_at().is_none(), "not before it was shown");
        quiet.shown(1_000);
        quiet.shown(1_400);
        assert_eq!(quiet.arms_at(), Some(1_500), "the first time counts");
        // A key that was on its way all the time, however late it is.
        quiet.begin_again(9_000);
        quiet.settle(9_499);
        assert!(!quiet.is_armed());
        quiet.settle(9_500);
        assert!(quiet.is_armed() && quiet.arms_at().is_none());
        quiet.begin_again(9_600);
        assert!(!quiet.is_armed());
    }
}
