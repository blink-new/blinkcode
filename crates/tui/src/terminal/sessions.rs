//! Earlier sessions for a list. That there are none is only said after a look that could read all of them.

use std::{thread, time::Duration};

use super::{Host, Inbox, inbox::Message};
use crate::commands::Choice;

/// What one look at the earlier sessions gave.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Sessions {
    pub found: Vec<Choice>,
    /// All of them could be read. Else there may be more in a moment.
    pub is_whole: bool,
}

/// Before each further look. Together two seconds: what another program has for itself is free again by then.
pub const AGAIN: [Duration; 6] = [
    Duration::from_millis(50),
    Duration::from_millis(100),
    Duration::from_millis(200),
    Duration::from_millis(400),
    Duration::from_millis(500),
    Duration::from_millis(750),
];

/// Look, and look again as long as not all could be read. What is found is there at once, and once more at the end.
pub(super) fn find(
    host: &dyn Host,
    inbox: &Inbox,
    (asked, query, everywhere): (u64, &str, bool),
    again: &[Duration],
) {
    let mut is_first = true;
    for pause in again.iter().map(Some).chain([None]) {
        let Sessions { found, is_whole } = host.sessions(query, everywhere);
        let is_last = is_whole || pause.is_none();
        if is_last || is_first && !found.is_empty() {
            let is_all_there_is = everywhere || !is_whole || !found.is_empty();
            let elsewhere = if is_all_there_is { 0 } else { host.sessions(query, true).found.len() };
            inbox.system(Message::Sessions {
                asked,
                sessions: found,
                elsewhere,
                is_whole,
                is_first,
                is_last,
            });
            is_first = false;
        }
        match pause {
            Some(pause) if !is_last => thread::sleep(*pause),
            _ => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

    use super::*;

    /// The first looks fail, and `then` is what the others give.
    struct Shaky {
        fails: usize,
        meanwhile: Vec<Choice>,
        then: Vec<Choice>,
        looks: AtomicUsize,
    }

    impl Host for Shaky {
        fn sessions(&self, _query: &str, everywhere: bool) -> Sessions {
            if everywhere {
                return Sessions { found: vec![choice("there")], is_whole: true };
            }
            match self.looks.fetch_add(1, SeqCst) < self.fails {
                true => Sessions { found: self.meanwhile.clone(), is_whole: false },
                false => Sessions { found: self.then.clone(), is_whole: true },
            }
        }
    }

    fn choice(value: &str) -> Choice {
        Choice { value: value.into(), ..Choice::default() }
    }

    /// The values, how many there are elsewhere, whether it is whole and whether it is the first answer.
    type Told = (Vec<String>, usize, bool, bool);

    fn told(fails: usize, meanwhile: &[&str], then: &[&str]) -> Vec<Told> {
        let all = |values: &[&str]| values.iter().map(|value| choice(value)).collect::<Vec<_>>();
        let host = Shaky { fails, meanwhile: all(meanwhile), then: all(then), looks: AtomicUsize::new(0) };
        let inbox = Inbox::new();
        find(&host, &inbox, (1, "", false), &[Duration::ZERO; 3]);
        let messages = inbox.take(None, false).system;
        let one = |message| match message {
            Message::Sessions { asked: 1, sessions, elsewhere, is_whole, is_first, is_last } => {
                assert!(is_last || !is_whole);
                (sessions.into_iter().map(|one| one.value).collect(), elsewhere, is_whole, is_first)
            }
            _ => panic!("something else"),
        };
        messages.into_iter().map(one).collect()
    }

    /// Nobody hears that there are no sessions because the first look failed, and nobody hears it when all of them did.
    #[test]
    fn a_look_that_fails_is_no_empty_list() {
        let list = |values: &[&str]| values.iter().map(|value| (*value).to_owned()).collect::<Vec<_>>();
        assert_eq!(told(0, &[], &["a"]), [(list(&["a"]), 0, true, true)]);
        assert_eq!(told(0, &[], &[]), [(list(&[]), 1, true, true)], "there are none, and so many elsewhere");
        for fails in 1..=3 {
            assert_eq!(told(fails, &[], &["a"]), [(list(&["a"]), 0, true, true)], "{fails}");
        }
        assert_eq!(told(4, &[], &["a"]), [(list(&[]), 0, false, true)], "it never could look");
        // What is there already is shown, and the rest comes when it can be read.
        let both = [(list(&["b"]), 0, false, true), (list(&["a", "b"]), 0, true, false)];
        assert_eq!(told(2, &["b"], &["a", "b"]), both);
        assert!((1..=3).contains(&AGAIN.iter().sum::<Duration>().as_secs()));
    }
}
