//! What the row above the prompt says changes slowly enough to be read. A model goes from thinking to a call and
//! back several times in a second, and thinks faster than anybody reads.

/// So long a word stands at least.
const WORD_MS: u64 = 1_000;
/// What is over sooner isn't said.
const SETTLED_MS: u64 = 400;
/// So long a sentence stands at least.
const SENTENCE_MS: u64 = 2_000;

/// The words that follow each other by themselves. Every other one is news, and is said at once.
const USUAL: [&str; 3] = ["Thinking", "Writing", "Working"];

#[derive(Debug, Default)]
pub(super) struct Steady {
    /// The agent whose conversation it is about.
    who: Option<String>,
    word: &'static str,
    word_at: u64,
    /// What goes on instead, and since when.
    next: Option<(&'static str, u64)>,
    sentence: String,
    sentence_at: u64,
}

impl Steady {
    /// What goes on now, and the last sentence that the model thought.
    pub(super) fn see(&mut self, who: Option<&str>, what: &str, sentence: Option<String>, now: u64) {
        let word = USUAL.into_iter().find(|usual| *usual == what);
        if word.is_none() || who != self.who.as_deref() || self.word.is_empty() {
            *self = Self {
                who: who.map(str::to_owned),
                word: word.unwrap_or_default(),
                word_at: now,
                ..Self::default()
            };
        }
        let Some(word) = word else { return };
        if word == self.word {
            self.next = None;
        } else {
            let since = self.next.filter(|(next, _)| *next == word).map_or(now, |(_, since)| since);
            self.next = Some((word, since));
            if self.changes_at().is_some_and(|at| at <= now) {
                (self.word, self.word_at, self.next) = (word, now, None);
            }
        }
        let was_read = self.sentence.is_empty() || now.saturating_sub(self.sentence_at) >= SENTENCE_MS;
        if self.word != "Thinking" {
            self.sentence.clear();
        } else if was_read && sentence.as_ref().is_none_or(|sentence| *sentence != self.sentence) {
            (self.sentence, self.sentence_at) = (sentence.unwrap_or_default(), now);
        }
    }

    /// When another word takes its place, if it still goes on then.
    pub(super) fn changes_at(&self) -> Option<u64> {
        self.next.map(|(_, since)| (since + SETTLED_MS).max(self.word_at + WORD_MS))
    }

    /// `None` when something else than the usual goes on.
    pub(super) fn word(&self) -> Option<&'static str> {
        Some(self.word).filter(|word| !word.is_empty())
    }

    pub(super) fn sentence(&self) -> Option<&str> {
        Some(&*self.sentence).filter(|sentence| !sentence.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As it was recorded: a call is written in 14 to 170 ms, runs for 80, and the model thinks again.
    #[test]
    fn what_is_over_at_once_is_not_said() {
        let mut steady = Steady::default();
        let mut words = Vec::new();
        let mut now = 1_000;
        for _ in 0..5 {
            for (what, ms) in [("Thinking", 1_300), ("Writing", 120), ("Working", 80)] {
                for _ in 0..ms / 20 {
                    steady.see(None, what, None, now);
                    words.push(steady.word().unwrap());
                    now += 20;
                }
            }
        }
        words.dedup();
        assert_eq!(words, ["Thinking"]);
        // What goes on for longer is said a moment later, and news at once.
        steady.see(None, "Thinking", None, now);
        steady.see(None, "Working", None, now);
        steady.see(None, "Working", None, now + 399);
        assert_eq!(steady.word(), Some("Thinking"));
        assert_eq!(steady.changes_at(), Some(now + 400));
        steady.see(None, "Working", None, now + 400);
        assert_eq!(steady.word(), Some("Working"));
        steady.see(None, "Stopping", None, now + 401);
        assert_eq!(steady.word(), None);
        steady.see(None, "Writing", None, now + 402);
        assert_eq!(steady.word(), Some("Writing"), "nothing stood there before it");
    }

    #[test]
    fn a_sentence_stays_until_it_can_have_been_read() {
        let mut steady = Steady::default();
        let mut see = |sentence: &str, now| {
            steady.see(None, "Thinking", Some(sentence.to_owned()), now);
            steady.sentence().unwrap_or_default().to_owned()
        };
        assert_eq!(see("First one.", 1_000), "First one.");
        assert_eq!(see("Second one.", 1_300), "First one.");
        assert_eq!(see("Third one.", 2_999), "First one.");
        assert_eq!(see("Third one.", 3_000), "Third one.");
        steady.see(None, "Thinking", None, 4_999);
        assert_eq!(steady.sentence(), Some("Third one."));
        steady.see(None, "Thinking", None, 5_000);
        assert_eq!(steady.sentence(), None, "the next step has begun, with no thought until now");
        steady.see(None, "Thinking", Some("Fourth one.".to_owned()), 5_010);
        steady.see(Some("a1"), "Thinking", None, 5_100);
        assert_eq!(steady.sentence(), None, "another agent has thoughts of its own");
    }
}
