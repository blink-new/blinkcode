//! Keys and tokens, and keeping them off the screen, out of the log and out of the session file.

use std::{
    borrow::Cow,
    fmt,
    ops::Range,
    sync::{Arc, PoisonError, RwLock},
};

/// A key or a token. It can't be serialised, and printing it shows only its kind and its end,
/// so it never reaches a file or an error message by accident.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// The value itself. Use it only to send or to save the secret.
    pub fn expose(&self) -> &str {
        &self.0
    }

    /// Enough to tell two keys apart: `blnk_ak_…wxyz`.
    pub fn hint(&self) -> String {
        let kind = blink_prefix(&self.0).map_or("", |end| &self.0[..end]);
        let rest: Vec<char> = self.0[kind.len()..].chars().collect();
        let end: String =
            if rest.len() >= 16 { rest[rest.len() - 4..].iter().collect() } else { String::new() };
        format!("{kind}…{end}")
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Secret({})", self.hint())
    }
}

impl fmt::Display for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.hint())
    }
}

/// Shorter values are ordinary words; hiding them would only garble text.
const SHORTEST_KNOWN: usize = 8;
/// A secret longer than this is found in whole text, and may be missed in a stream.
const LONGEST_IN_STREAM: usize = 8 * 1024;

/// Takes secrets out of text: every Blink key, and the other values it was told about. Clones
/// share what they know, so a key that comes later is hidden everywhere from then on, also in
/// what is being printed at that moment.
#[derive(Debug, Clone, Default)]
pub struct Masker {
    /// Longest first, so that a key that begins with another one is hidden whole. The list is
    /// replaced and never changed, so that whoever reads it holds the lock for an instant.
    known: Arc<RwLock<Arc<[Secret]>>>,
}

impl Masker {
    pub fn new(known: impl IntoIterator<Item = Secret>) -> Self {
        let masker = Self::default();
        masker.add(known);
        masker
    }

    /// From now on these are hidden too.
    pub fn add(&self, more: impl IntoIterator<Item = Secret>) {
        let known = self.known();
        let is_new = |secret: &Secret| secret.expose().len() >= SHORTEST_KNOWN && !known.contains(secret);
        let more: Vec<Secret> = more.into_iter().filter(is_new).collect();
        if more.is_empty() {
            return;
        }
        let mut known = self.known.write().unwrap_or_else(PoisonError::into_inner);
        let mut all: Vec<Secret> = known.iter().cloned().chain(more).collect();
        all.sort_by_key(|secret| std::cmp::Reverse(secret.expose().len()));
        all.dedup();
        *known = all.into();
    }

    fn known(&self) -> Arc<[Secret]> {
        Arc::clone(&self.known.read().unwrap_or_else(PoisonError::into_inner))
    }

    pub fn mask<'a>(&self, text: &'a str) -> Cow<'a, str> {
        let mut out = String::new();
        let mut done = 0;
        for span in self.spans(text) {
            out.push_str(&text[done..span.start]);
            let kind = blink_prefix(&text[span.start..]).unwrap_or(0);
            out.push_str(&text[span.start..span.start + kind]);
            out.push_str("[hidden]");
            done = span.end;
        }
        if done == 0 {
            return Cow::Borrowed(text);
        }
        out.push_str(&text[done..]);
        Cow::Owned(out)
    }

    /// For text that arrives in pieces, where a key can be cut in two.
    pub fn stream(&self) -> MaskStream {
        MaskStream { masker: self.clone(), held: String::new() }
    }

    /// Where secrets are, in order and apart from each other.
    fn spans(&self, text: &str) -> Vec<Range<usize>> {
        let mut spans: Vec<Range<usize>> =
            text.match_indices("blnk_").filter_map(|(at, _)| blink_key(text, at)).collect();
        for secret in self.known().iter() {
            spans.extend(text.match_indices(secret.expose()).map(|(at, found)| at..at + found.len()));
        }
        spans.sort_by_key(|span| (span.start, std::cmp::Reverse(span.end)));
        let mut merged: Vec<Range<usize>> = Vec::with_capacity(spans.len());
        for span in spans {
            match merged.last_mut() {
                Some(last) if span.start < last.end => last.end = last.end.max(span.end),
                _ => merged.push(span),
            }
        }
        merged
    }
}

/// Masks a stream. It holds back only the end of the text that may be the beginning of a key,
/// so that other text is shown at once, also in languages that write no spaces.
#[derive(Debug, Clone)]
pub struct MaskStream {
    masker: Masker,
    held: String,
}

impl MaskStream {
    /// Takes the next piece and gives the text that is safe to show.
    pub fn push(&mut self, piece: &str) -> String {
        self.held.push_str(piece);
        let cut = self.unfinished();
        let rest = self.held.split_off(cut);
        let ready = std::mem::replace(&mut self.held, rest);
        // However long a key gets, it is hidden as one, so its beginning is enough to keep.
        if self.held.len() > LONGEST_IN_STREAM && blink_prefix(&self.held).is_some() {
            self.held.truncate(BLINK_PREFIX + 1);
        }
        self.masker.mask(&ready).into_owned()
    }

    /// The text still held back, once the stream has ended.
    pub fn finish(self) -> String {
        self.masker.mask(&self.held).into_owned()
    }

    /// Where the end of the text begins that could still become a secret.
    fn unfinished(&self) -> usize {
        let text = &self.held;
        let growing_key = text
            .match_indices("blnk_")
            .filter_map(|(at, _)| blink_key(text, at))
            .find(|key| key.end == text.len())
            .map(|key| key.start);
        let mut from = growing_key.unwrap_or(text.len());
        let known = self.masker.known();
        let longest = known.first().map_or(0, |secret| secret.expose().len());
        let reach = longest.clamp(BLINK_PREFIX + 1, LONGEST_IN_STREAM);
        let start = floor_char_boundary(text, text.len().saturating_sub(reach));
        for (at, _) in text[start..].char_indices().map(|(at, c)| (start + at, c)) {
            if at >= from {
                break;
            }
            let end = &text[at..];
            let begins =
                |secret: &Secret| secret.expose().len() > end.len() && secret.expose().starts_with(end);
            if begins_blink_key(end) || known.iter().any(begins) {
                from = at;
                break;
            }
        }
        // A known secret that is whole but overlaps the cut stays with it.
        match self.masker.spans(text).into_iter().find(|span| span.start < from && from < span.end) {
            Some(span) => span.start,
            None => from,
        }
    }
}

fn floor_char_boundary(text: &str, mut at: usize) -> usize {
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

const BLINK_PREFIX: usize = "blnk_xx_".len();

/// Whether the whole text could be the first letters of a Blink key.
fn begins_blink_key(text: &str) -> bool {
    text.len() <= BLINK_PREFIX
        && text.bytes().enumerate().all(|(at, byte)| match at {
            0..5 => byte == b"blnk_"[at],
            5 | 6 => byte.is_ascii_lowercase(),
            _ => byte == b'_',
        })
}

/// The length of `blnk_xx_` at the start of the text.
fn blink_prefix(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    let kind = bytes.strip_prefix(b"blnk_")?;
    (kind.len() >= 3 && kind[..2].iter().all(u8::is_ascii_lowercase) && kind[2] == b'_').then_some(8)
}

fn blink_key(text: &str, at: usize) -> Option<Range<usize>> {
    let prefix = blink_prefix(&text[at..])?;
    let body = text[at + prefix..]
        .bytes()
        .take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        .count();
    (body > 0).then_some(at..at + prefix + body)
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "blnk_ak_TESTTESTTESTTESTTESTTESTwxyz";

    /// The provider of a session can change, and its key with it.
    #[test]
    fn a_key_that_comes_later_is_hidden_in_a_stream_that_runs() {
        let masker = Masker::new([Secret::new("first-key-123")]);
        let mut stream = masker.stream();
        let mut shown = stream.push("first-key-123 second-key-456 ");
        masker.clone().add([Secret::new("second-key-456"), Secret::new("first-key-123")]);
        shown += &stream.push("and second-k");
        shown += &stream.push("ey-456");
        shown += &stream.finish();
        assert_eq!(shown, "[hidden] second-key-456 and [hidden]");
        assert_eq!(masker.mask("first-key-123, second-key-456"), "[hidden], [hidden]");
    }

    #[test]
    fn printing_a_secret_shows_only_its_kind_and_end() {
        let secret = Secret::new(KEY);
        assert_eq!(secret.to_string(), "blnk_ak_…wxyz");
        assert_eq!(format!("{secret:?}"), "Secret(blnk_ak_…wxyz)");
        assert_eq!(Secret::new("hunter2").to_string(), "…");
        assert_eq!(Secret::new("").to_string(), "…");
        assert_eq!(Secret::new("пароль-пароль-пароль").to_string(), "…роль");
    }

    /// MODEL-052, SAFE-080
    #[test]
    fn keys_are_taken_out_of_text() {
        let masker = Masker::new([
            Secret::new("sk-other-provider"),
            Secret::new("sk-other-provider-long"),
            Secret::new("a"),
        ]);
        assert_eq!(
            masker.mask(&format!("Incorrect API key provided: {KEY}. A=sk-other-provider-long;")),
            "Incorrect API key provided: blnk_ak_[hidden]. A=[hidden];"
        );
        assert!(matches!(masker.mask("a blnk_ or blnk_ak_ alone, blnk_AK_x"), Cow::Borrowed(_)));
        assert_eq!(masker.mask("é blnk_oa_x é"), "é blnk_oa_[hidden] é");
    }

    #[test]
    fn overlapping_secrets_are_hidden_as_one() {
        let masker = Masker::new([Secret::new("abcdefgh"), Secret::new("fghijklm")]);
        assert_eq!(masker.mask("<abcdefghijklm>"), "<[hidden]>");
    }

    #[test]
    fn a_key_cut_anywhere_is_still_hidden() {
        let masker = Masker::new([Secret::new("sk-other-provider")]);
        let text = format!("one {KEY}\nпривет sk-other-provider, end");
        for size in 1..text.len() {
            let mut stream = masker.stream();
            let mut out = String::new();
            let mut pending = Vec::new();
            for byte in text.bytes() {
                pending.push(byte);
                if pending.len() >= size
                    && let Ok(piece) = std::str::from_utf8(&pending)
                {
                    out.push_str(&stream.push(piece));
                    pending.clear();
                }
            }
            out.push_str(&stream.push(std::str::from_utf8(&pending).unwrap()));
            out.push_str(&stream.finish());
            assert_eq!(out, "one blnk_ak_[hidden]\nпривет [hidden], end", "in pieces of {size}");
        }
    }

    /// An answer in Chinese or Japanese has no spaces to wait for.
    #[test]
    fn text_is_shown_at_once_unless_it_may_begin_a_key() {
        let mut stream = Masker::new([Secret::new("sk-other-provider")]).stream();
        for piece in ["银行今天", "早上把钱送到了。", "Let", " me look", "x", "a_c"] {
            assert_eq!(stream.push(piece), piece);
        }
        assert_eq!(stream.push("the b"), "the ");
        assert_eq!(stream.push("lnk"), "");
        assert_eq!(stream.push(" is a sound, sk"), "blnk is a sound, ");
        assert_eq!(stream.push("-ot"), "");
        assert_eq!(stream.push("to"), "sk-otto");
        assert_eq!(stream.finish(), "");
    }

    #[test]
    fn an_endless_key_is_hidden_as_one_and_does_not_fill_the_memory() {
        let mut stream = Masker::default().stream();
        assert_eq!(stream.push("a blnk_ak_"), "a ");
        for _ in 0..1_000 {
            assert_eq!(stream.push(&"x".repeat(1_000)), "");
        }
        assert!(stream.held.len() <= LONGEST_IN_STREAM);
        assert_eq!(stream.push(" end"), "blnk_ak_[hidden] end");
    }

    #[test]
    fn a_long_line_without_spaces_flows_and_hides_the_key_in_it() {
        let masker = Masker::new([Secret::new("sk-other-provider")]);
        let text = format!("{}+sk-other-provider+{}", "é".repeat(20_000), "y".repeat(60_000));
        let mut stream = masker.stream();
        let mut out = String::new();
        let mut rest = text.as_str();
        while !rest.is_empty() {
            let cut = floor_char_boundary(rest, rest.len().min(777));
            out.push_str(&stream.push(&rest[..cut]));
            assert!(stream.held.len() < 3 * LONGEST_IN_STREAM);
            rest = &rest[cut..];
        }
        out.push_str(&stream.finish());
        assert_eq!(out, text.replace("sk-other-provider", "[hidden]"));
    }
}
