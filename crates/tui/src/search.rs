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
    if query.is_empty() || !contains(text, query) {
        return 0;
    }
    let folded = fold(text).text;
    if query.contains(' ') {
        return folded.split_whitespace().collect::<Vec<_>>().join(" ").matches(query).count();
    }
    folded.matches(query).count()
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
        let text = "x Café y";
        let ranges = fold(text).find(&query("cafe"));
        assert_eq!(&text[ranges[0].0..ranges[0].1], "Café");
        assert_eq!(fold("end").find("end"), [(0, usize::MAX)]);
    }
}
