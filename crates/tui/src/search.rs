//! Finding words in a conversation, however they are written.

/// A text made comparable: small letters, without accents and invisible joiners.
pub struct Folded {
    text: String,
    /// For every byte of `text`, where it comes from.
    from: Vec<usize>,
}

pub fn fold(text: &str) -> Folded {
    let mut out = Folded { text: String::with_capacity(text.len()), from: Vec::with_capacity(text.len()) };
    for (at, letter) in text.char_indices() {
        if letter.is_ascii() {
            out.text.push(letter.to_ascii_lowercase());
            out.from.push(at);
            continue;
        }
        if matches!(letter, '\u{300}'..='\u{36f}' | '\u{200b}'..='\u{200d}' | '\u{2060}' | '\u{ad}') {
            continue;
        }
        let begin = out.text.len();
        if letter == 'ß' {
            out.text.push_str("ss");
        } else {
            out.text.push(crate::fuzzy::base(letter));
        }
        out.from.resize(out.from.len() + out.text.len() - begin, at);
    }
    out
}

impl Folded {
    /// The byte ranges of the original text where `query`, itself folded, stands.
    pub fn find(&self, query: &str) -> Vec<(usize, usize)> {
        self.each(query).collect()
    }

    /// The same one by one, for a text in which there can be a million.
    pub fn each(&self, query: &str) -> impl Iterator<Item = (usize, usize)> {
        let end = |at: usize| self.from.get(at).copied();
        let text = if query.is_empty() { "" } else { &*self.text };
        text.match_indices(query)
            .filter(|(_, found)| !found.is_empty())
            .map(move |(at, found)| (self.from[at], end(at + found.len()).unwrap_or(usize::MAX)))
    }
}

pub fn query(text: &str) -> String {
    fold(text).text
}

/// Is `query` somewhere in `text`? Line breaks and runs of spaces count as one space.
pub fn contains(text: &str, query: &str) -> bool {
    if text.is_ascii() && query.is_ascii() && !query.contains(' ') {
        return find_ascii(text.as_bytes(), query.as_bytes());
    }
    let folded = fold(text).text;
    folded.contains(query)
        || (query.contains(' ') && folded.split_whitespace().collect::<Vec<_>>().join(" ").contains(query))
}

/// Where in `text` a word begins with `query`, or several words as they follow each other there.
pub fn word_at(text: &str, query: &str) -> Option<usize> {
    let text = fold(text).text.split_whitespace().collect::<Vec<_>>().join(" ");
    let begins = |at: &usize| !text[..*at].chars().next_back().is_some_and(char::is_alphanumeric);
    text.match_indices(query).map(|(at, _)| at).find(begins)
}

/// How often `query` stands in `text`, read as [`contains`] reads it.
pub fn count(text: &str, query: &str) -> usize {
    if query.is_empty() {
        return 0;
    }
    if text.is_ascii() && query.is_ascii() {
        return count_ascii(text.as_bytes(), query.as_bytes());
    }
    count_folded(text, query)
}

fn count_folded(text: &str, query: &str) -> usize {
    let folded = fold(text).text;
    if query.contains(' ') {
        return folded.split_whitespace().collect::<Vec<_>>().join(" ").matches(query).count();
    }
    folded.matches(query).count()
}

/// The same in place. A search goes through a hundred MB of thoughts, and a copy of each costs more than the look.
fn count_ascii(text: &[u8], query: &[u8]) -> usize {
    let is_space = |byte: u8| matches!(byte, b'\t'..=b'\r' | b' ');
    let end = text.iter().rposition(|byte| !is_space(*byte)).map_or(0, |at| at + 1);
    let begin = text.iter().position(|byte| !is_space(*byte)).unwrap_or(0);
    let Some(text) = text.get(begin..end) else { return 0 };
    // Where the query ends when it stands at this place.
    let ends = |from: usize| {
        let mut at = from;
        for wanted in query {
            let byte = *text.get(at)?;
            if *wanted != b' ' {
                byte.eq_ignore_ascii_case(wanted).then_some(())?;
                at += 1;
                continue;
            }
            // One space stands for all there are, so it begins where they do.
            let is_first = is_space(byte) && (at > from || at == 0 || !is_space(text[at - 1]));
            is_first.then_some(())?;
            at += text[at..].iter().take_while(|byte| is_space(**byte)).count();
        }
        Some(at)
    };
    let (small, large) = (query[0].to_ascii_lowercase(), query[0].to_ascii_uppercase());
    let (mut at, mut count) = (0, 0);
    while let Some(found) = text.get(at..).and_then(|rest| {
        rest.iter().position(|byte| *byte == small || *byte == large || small == b' ' && is_space(*byte))
    }) {
        at += found;
        match ends(at) {
            Some(end) => (at, count) = (end, count + 1),
            None => at += 1,
        }
    }
    count
}

fn find_ascii(text: &[u8], query: &[u8]) -> bool {
    let Some((first, rest)) = query.split_first() else { return true };
    let mut at = 0;
    while let Some(found) = text[at..].iter().position(|byte| byte.eq_ignore_ascii_case(first)) {
        at += found + 1;
        if text[at..].len() < rest.len() {
            return false;
        }
        if text[at..at + rest.len()].eq_ignore_ascii_case(rest) {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    /// TUI-121, TUI-122
    #[test]
    fn words_are_found_however_they_are_written() {
        for (text, wanted) in [
            ("ein cafe\u{301} hier", "café"),
            ("die straße", "STRASSE"),
            ("one\nword after", "one word"),
            ("a [a- (a+)+$ \\ b", "(a+)+$"),
            ("[a-", "[A-"),
            ("می\u{200c}خواهم", "میخواهم"),
        ] {
            assert!(contains(text, &query(wanted)), "{wanted} in {text}");
        }
        assert!(!contains("nothing here", &query("word")));
        for (text, wanted, times) in [
            ("one\n  two one\ttwo\n", "one two", 2),
            ("one\n  two one\ttwo\n", "two ", 1),
            (" one one", " one", 1),
            ("aaaa", "aa", 2),
            ("a  b", "a  b", 0),
            (" \n ", "a", 0),
            ("", "a", 0),
        ] {
            assert_eq!(count(text, wanted), times, "{wanted:?} in {text:?}");
        }
        let text = "x Café y";
        let ranges = fold(text).find(&query("cafe"));
        assert_eq!(&text[ranges[0].0..ranges[0].1], "Café");
        assert_eq!(fold("end").find("end"), [(0, usize::MAX)]);
    }

    /// Plain text is counted in place. It has to come to the same as a folded copy, whatever spaces there are.
    #[test]
    fn counting_in_place_comes_to_the_same() {
        let mut seed = 7_u32;
        let mut next = |most: usize| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (seed >> 16) as usize % most
        };
        let mut words = |most: usize, letters: &[u8]| -> String {
            (0..next(most)).map(|_| char::from(letters[next(letters.len())])).collect()
        };
        for _ in 0..50_000 {
            let text = words(24, b"abAB \n\t\x0b ");
            let wanted = query(&words(5, b"abA "));
            if !wanted.is_empty() {
                assert_eq!(count(&text, &wanted), count_folded(&text, &wanted), "{wanted:?} in {text:?}");
            }
        }
    }
}
