//! What the person wrote, as far as the record in place of a conversation has room for it.
//!
//! All of it when it fits. When it doesn't, what they ruled comes first, then their first
//! message, which is the task, and then the newest. The program does this and no model, so a
//! rule is never retold in other words.

use blinkcode_models::estimate_tokens;

use crate::{SessionLog, fit::within, rules::rules_in};

/// The person's words for one record.
#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct Carried {
    /// Rules from messages that are left out.
    pub rules: Vec<String>,
    /// Rules that found no room. Only a person with hundreds of them, or a tiny window, gets here.
    pub rules_left_out: usize,
    /// The oldest messages, then how many are missing, then the newest.
    pub first: Vec<String>,
    pub left_out: usize,
    pub last: Vec<String>,
    /// Says where all of it is.
    pub place: Option<String>,
}

/// `rules` are those of messages that an earlier record left out.
pub(crate) fn carry(words: &[String], rules: &[String], room: u64, log: &dyn SessionLog) -> Carried {
    let whole = || log.keep(&words.join("\n\n")).map(|path| path.display().to_string());
    let size = |texts: &[String]| texts.iter().map(|text| estimate_tokens(text) + 8).sum::<u64>();
    let all: Vec<String> = words.iter().map(|text| within(text, room / 3)).collect();
    if rules.is_empty() && size(&all) <= room {
        return Carried { first: all, ..Carried::default() };
    }

    let mut every: Vec<&str> = Vec::new();
    for rule in rules.iter().map(String::as_str).chain(words.iter().flat_map(|text| rules_in(text))) {
        if !every.contains(&rule) {
            every.push(rule);
        }
    }
    // The newest first, because a later rule can change an earlier one.
    let (mut left, mut kept_rules) = (room / 2, Vec::new());
    for rule in every.iter().rev() {
        let size = estimate_tokens(rule) + 2;
        if size > left {
            break;
        }
        left -= size;
        kept_rules.push((*rule).to_owned());
    }
    kept_rules.reverse();
    let rules_left_out = every.len() - kept_rules.len();

    let first: Vec<String> = all.first().map(|text| within(text, room / 6)).into_iter().collect();
    let mut left = room.saturating_sub(size(&kept_rules) + size(&first));
    let rest = all.get(1..).unwrap_or_default();
    let mut last: Vec<String> = Vec::new();
    for text in rest.iter().rev() {
        let size = estimate_tokens(text) + 8;
        if size > left {
            break;
        }
        left -= size;
        last.push(text.clone());
    }
    last.reverse();
    let left_out = rest.len() - last.len();
    let is_there = |rule: &String| first.iter().chain(&last).any(|text| text.contains(rule.as_str()));
    kept_rules.retain(|rule| !is_there(rule));
    let place = if left_out > 0 || rules_left_out > 0 { whole() } else { None };
    Carried { rules: kept_rules, rules_left_out, first, left_out, last, place }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Unrecorded;

    fn texts(texts: &[&str]) -> Vec<String> {
        texts.iter().map(|text| (*text).to_owned()).collect()
    }

    #[test]
    fn everything_is_carried_as_long_as_it_fits() {
        let words = texts(&["Fix it.", "Never push.", "And now?"]);
        let carried = carry(&words, &[], 1_000, &Unrecorded::default());
        assert_eq!(carried, Carried { first: words, ..Carried::default() });
    }

    /// MODEL-201: 500 messages, and the rule in the third is there word for word, also after a
    /// second record and in a tiny window.
    #[test]
    fn a_rule_outlives_the_message_it_was_in() {
        let rule = "Never push to main, and don't touch the folder api/ whatever happens.";
        let mut words = texts(&["Build a parser.", "Start.", rule]);
        words.extend((0..500).map(|n| format!("Look at part {n} of the work.")));
        for room in [200, 1_000, 5_000] {
            let carried = carry(&words, &[], room, &Unrecorded::default());
            assert_eq!(carried.rules, [rule], "{room}");
            assert_eq!((carried.first.as_slice(), carried.rules_left_out), (&words[..1], 0));
            assert_eq!(carried.last.last(), words.last());
            assert_eq!(carried.first.len() + carried.left_out + carried.last.len(), words.len());
            // After a restart only what was carried is known.
            let known = [carried.first, carried.last, texts(&["Go on."])].concat();
            let again = carry(&known, &carried.rules, room, &Unrecorded::default());
            assert_eq!(again.rules, [rule], "{room}");
        }
    }

    #[test]
    fn rules_without_room_are_counted() {
        let words: Vec<String> = (0..400).map(|n| format!("Never touch file number {n}.")).collect();
        let carried = carry(&words, &[], 1_000, &Unrecorded::default());
        assert!(carried.rules_left_out > 200 && !carried.rules.is_empty());
        let newest = [carried.rules.clone(), carried.last].concat();
        assert!(newest.contains(&"Never touch file number 399.".to_owned()));
        let long = texts(&[&"word ".repeat(9_000), "Go."]);
        assert!(estimate_tokens(&carry(&long, &[], 900, &Unrecorded::default()).first[0]) < 400);
    }
}
