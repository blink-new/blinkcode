//! Keys and tokens, and keeping them off the screen, out of the log and out of the session file.

use std::{
    borrow::Cow,
    fmt,
    ops::Range,
    sync::{Arc, PoisonError, RwLock},
};

use zeroize::Zeroize;

use crate::forms::Forms;

/// A key or a token. It can't be serialised, and printing it shows only its kind and its end,
/// so it never reaches a file or an error message by accident. Its memory is wiped at the end.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Drop for Secret {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

impl Secret {
    /// A shorter one is not hidden in text, where it would be an ordinary word.
    pub const SHORTEST_HIDDEN: usize = 8;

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
const SHORTEST_KNOWN: usize = Secret::SHORTEST_HIDDEN;
/// A part this long of an encoded value can't be there by chance.
const SHORTEST_PART: usize = 16;
/// Of a value of several lines, a word this long is hidden by itself, as a line of a certificate is.
const LONG_WORD: usize = 32;
/// A secret longer than this is found in whole text, and may be missed in a stream.
const LONGEST_IN_STREAM: usize = 8 * 1024;
const GRAM: usize = 4;

/// Takes secrets out of text: every Blink key, and the other values it was told about. What one
/// copy learns, all copies know, also streams that have begun.
#[derive(Clone, Default)]
pub struct Masker {
    known: Arc<RwLock<Arc<Known>>>,
}

#[derive(Clone)]
struct Known {
    /// Longest first, so that a key that begins with another one is hidden whole.
    whole: Vec<Secret>,
    /// Every four bytes in a row of the forms that are hidden in parts too, sorted.
    grams: Vec<u32>,
    shortest_part: usize,
    /// There is a value that a command may print, and not only keys of ours.
    of_commands: bool,
}

impl Default for Known {
    fn default() -> Self {
        Self::hiding_parts_of(SHORTEST_PART)
    }
}

impl Drop for Known {
    fn drop(&mut self) {
        self.grams.zeroize();
    }
}

impl Known {
    fn hiding_parts_of(shortest_part: usize) -> Self {
        Self { whole: Vec::new(), grams: Vec::new(), shortest_part, of_commands: false }
    }

    fn add(&mut self, forms: Vec<Secret>, in_parts: bool) {
        if in_parts {
            self.grams.extend(forms.iter().flat_map(|form| form.0.as_bytes().windows(GRAM).map(gram)));
        }
        self.whole.extend(forms);
        self.whole.sort_by(|a, b| (b.0.len(), &b.0).cmp(&(a.0.len(), &a.0)));
        self.whole.dedup();
        self.grams.sort_unstable();
        self.grams.dedup();
    }

    /// The first byte of the last run of known bytes that reaches the end of the text.
    fn open_part(&self, text: &str) -> usize {
        let bytes = text.as_bytes();
        let mut from = bytes.len();
        while from > 0 && bytes.len() - from < LONGEST_IN_STREAM {
            let end = from.saturating_sub(1) + GRAM;
            if end <= bytes.len() && !self.has(&bytes[from - 1..end]) {
                break;
            }
            from -= 1;
        }
        if bytes.len() - from >= GRAM { floor_char_boundary(text, from) } else { bytes.len() }
    }

    fn has(&self, four: &[u8]) -> bool {
        self.grams.binary_search(&gram(four)).is_ok()
    }

    /// Parts of the forms, wherever they were cut.
    fn parts(&self, text: &str) -> Vec<Range<usize>> {
        let mut parts = Vec::new();
        if self.grams.is_empty() {
            return parts;
        }
        let mut begun = None;
        let grams = text.as_bytes().windows(GRAM).map(|four| self.has(four)).chain([false]);
        for (at, is_known) in grams.enumerate() {
            match (is_known, begun) {
                (true, None) => begun = Some(at),
                (false, Some(from)) => {
                    let end = at + GRAM - 1;
                    if end - from >= self.shortest_part {
                        parts.push(floor_char_boundary(text, from)..ceil_char_boundary(text, end));
                    }
                    begun = None;
                }
                _ => {}
            }
        }
        parts
    }
}

fn gram(four: &[u8]) -> u32 {
    four.iter().fold(0, |all, byte| all << 8 | u32::from(*byte))
}

impl fmt::Debug for Masker {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Masker({} forms)", self.now().whole.len())
    }
}

impl Masker {
    /// For keys that no command ever gets: they are hidden as they are, and in no other form.
    pub fn new(known: impl IntoIterator<Item = Secret>) -> Self {
        let masker = Self::default();
        masker.add(known);
        masker
    }

    /// From now on these are hidden too, as with [`new`](Self::new).
    pub fn add(&self, more: impl IntoIterator<Item = Secret>) {
        let now = self.now();
        let is_new = |secret: &Secret| secret.0.len() >= SHORTEST_KNOWN && !now.whole.contains(secret);
        let more: Vec<Secret> = more.into_iter().filter(is_new).collect();
        if !more.is_empty() {
            let mut known = self.known.write().unwrap_or_else(PoisonError::into_inner);
            Arc::make_mut(&mut known).add(more, false);
        }
    }

    /// For the output of a command that has these values. It is meant for nobody else, so it hides
    /// them whatever their length, and parts of them too: text that is garbled there hurts less than
    /// a password that is seen.
    pub fn of_command<'a>(known: impl IntoIterator<Item = &'a Secret>) -> Self {
        let mut all = Known::hiding_parts_of(SHORTEST_KNOWN);
        all.of_commands = true;
        for secret in known {
            let Forms { like_text, in_code } = Forms::of(secret.expose());
            let mut forms = [like_text, in_code].concat();
            // Of a very short one every other word would be a form.
            forms.retain(|form| form.0.len() >= GRAM);
            forms.extend([secret.expose(), secret.expose().trim()].map(Secret::new));
            forms.retain(|form| !form.0.is_empty());
            all.add(forms, true);
        }
        Self { known: Arc::new(RwLock::new(Arc::new(all))) }
    }

    /// Hides this value from now on, also as Base64, in an address, in JSON and in hexadecimal. One
    /// of fewer than 8 characters stays visible.
    pub fn learn(&self, secret: &Secret) {
        let value = secret.expose().trim();
        if value.len() < SHORTEST_KNOWN {
            return;
        }
        let Forms { mut like_text, mut in_code } = Forms::of(value);
        like_text.push(Secret::new(value));
        if value.contains('\n') {
            like_text
                .extend(value.split_whitespace().filter(|word| word.len() >= LONG_WORD).map(Secret::new));
        }
        for forms in [&mut like_text, &mut in_code] {
            forms.retain(|form| form.0.len() >= SHORTEST_KNOWN);
        }
        let mut known = self.known.write().unwrap_or_else(PoisonError::into_inner);
        let new = Arc::make_mut(&mut known);
        new.of_commands = true;
        // Parts of it may be ordinary words, as in `postgres://user:password@localhost`.
        new.add(like_text, false);
        new.add(in_code, true);
    }

    /// Whether it knows a value that was given to a command. Until then the output of commands
    /// needs no search before it is saved.
    pub fn knows_of_commands(&self) -> bool {
        self.now().of_commands
    }

    fn now(&self) -> Arc<Known> {
        Arc::clone(&self.known.read().unwrap_or_else(PoisonError::into_inner))
    }

    pub fn mask<'a>(&self, text: &'a str) -> Cow<'a, str> {
        self.now().mask(text)
    }

    /// For text that arrives in pieces, where a key can be cut in two.
    pub fn stream(&self) -> MaskStream {
        MaskStream { masker: self.clone(), held: String::new() }
    }
}

impl Known {
    fn mask<'a>(&self, text: &'a str) -> Cow<'a, str> {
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

    /// Where secrets are, in order and apart from each other.
    fn spans(&self, text: &str) -> Vec<Range<usize>> {
        let mut spans: Vec<Range<usize>> =
            text.match_indices("blnk_").filter_map(|(at, _)| blink_key(text, at)).collect();
        for secret in &self.whole {
            spans.extend(text.match_indices(secret.expose()).map(|(at, found)| at..at + found.len()));
        }
        spans.extend(self.parts(text));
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
    pub fn masker(&self) -> &Masker {
        &self.masker
    }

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

    /// Whether it holds back nothing, so that the next text can be looked at by itself.
    pub fn is_empty(&self) -> bool {
        self.held.is_empty()
    }

    /// The text still held back, once the stream has ended.
    pub fn finish(self) -> String {
        self.masker.mask(&self.held).into_owned()
    }

    /// Where the end of the text begins that could still become a secret.
    fn unfinished(&self) -> usize {
        let text = &self.held;
        let known = self.masker.now();
        let growing_key = text
            .match_indices("blnk_")
            .filter_map(|(at, _)| blink_key(text, at))
            .find(|key| key.end == text.len())
            .map(|key| key.start);
        let mut from = growing_key.unwrap_or(text.len()).min(known.open_part(text));
        let longest = known.whole.first().map_or(0, |secret| secret.expose().len());
        let reach = longest.clamp(BLINK_PREFIX + 1, LONGEST_IN_STREAM);
        let start = floor_char_boundary(text, text.len().saturating_sub(reach));
        for (at, _) in text[start..].char_indices().map(|(at, c)| (start + at, c)) {
            if at >= from {
                break;
            }
            let end = &text[at..];
            let begins =
                |secret: &Secret| secret.expose().len() > end.len() && secret.expose().starts_with(end);
            if begins_blink_key(end) || known.whole.iter().any(begins) {
                from = at;
                break;
            }
        }
        // Of an endless one enough is kept to know the rest of it.
        if text.len() - from >= LONGEST_IN_STREAM && growing_key.is_none() {
            return floor_char_boundary(text, text.len() - LONGEST_IN_STREAM / 2);
        }
        // A known secret that is whole but overlaps the cut stays with it.
        match known.spans(text).into_iter().find(|span| span.start < from && from < span.end) {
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

fn ceil_char_boundary(text: &str, mut at: usize) -> usize {
    while !text.is_char_boundary(at) {
        at += 1;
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

    /// F-0690
    #[test]
    fn a_value_that_is_learned_is_hidden_in_every_form_and_everywhere() {
        let masker = Masker::default();
        let mut running = masker.clone().stream();
        assert_eq!(running.push("before"), "before");
        masker.learn(&Secret::new("sk_live_51HxQ/w7=z\n"));
        for text in [
            "sk_live_51HxQ/w7=z",
            "c2tfbGl2ZV81MUh4US93Nz16",
            "sk_live_51HxQ%2Fw7%3Dz",
            "sk_live_51HxQ%2fw7%3dz",
            "736b5f6c6976655f35314878512f77373d7a",
        ] {
            let around = |inside: &str| format!("<{inside}> é");
            assert_eq!(masker.mask(&around(text)), around("[hidden]"));
            let mut stream = masker.stream();
            let mut out: String = around(text).chars().map(|c| stream.push(&c.to_string())).collect();
            out.push_str(&stream.finish());
            assert_eq!(out, around("[hidden]"));
            assert_eq!(running.push(&around(text)) + &running.clone().finish(), around("[hidden]"));
            running = masker.stream();
        }
        // `base64` breaks a long one into lines.
        assert_eq!(masker.mask("736b5f6c6976655f3531\n4878512f77373d7a."), "[hidden]\n[hidden].");
        let user = "dXNlcjpza19saXZlXzUxSHhRL3c3PXo=";
        assert!(!masker.mask(user).contains("saXZlXzUxSHhRL3c3"), "{}", masker.mask(user));
        assert!(matches!(masker.mask("sk_live_ is how such keys begin"), Cow::Borrowed(_)));
    }

    #[test]
    fn words_of_a_known_address_are_ordinary_words() {
        let masker = Masker::default();
        masker.learn(&Secret::new("postgres://admin:hunter2@localhost:5432/app"));
        masker.learn(&Secret::new("admin"));
        let text = "postgres://localhost:5432/app is there, says admin";
        assert!(matches!(masker.mask(text), Cow::Borrowed(_)));
    }

    #[test]
    fn a_certificate_is_hidden_line_by_line() {
        let line = "MIIEvQIBADANBgkqhkiG9w0BAQEFAASCBKcwggSj";
        let masker = Masker::default();
        masker.learn(&Secret::new(format!("-----BEGIN KEY-----\n{line}\n{line}\n-----END KEY-----")));
        assert_eq!(masker.mask(&format!("  {line}\r\n")), "  [hidden]\r\n");
    }

    /// F-0690. The output of the one command that has the value.
    #[test]
    fn the_command_that_has_it_can_not_show_a_part_of_it() {
        let own = |value: &str| Masker::of_command([&Secret::new(value)]);
        let masker = own("sk_live_51HxQw7zPq");
        assert_eq!(masker.mask("sk_live_5\n1HxQw7zPq"), "[hidden]\n[hidden]");
        assert_eq!(masker.mask("73 6b 5f 6c 69 76 65 5f  35 31 48"), "[hidden][hidden]");
        assert_eq!(masker.mask("nothing of it"), "nothing of it");
        assert_eq!(own("admin").mask("user admin, YWRtaW4="), "user [hidden], [hidden]4=");
        assert_eq!(own("7").mask("a 7 and 17"), "a [hidden] and 1[hidden]");
        assert_eq!(own("").mask("nothing"), "nothing");
    }

    #[test]
    fn an_endless_part_does_not_fill_the_memory() {
        let masker = Masker::of_command([&Secret::new("aaaaaaaaaaaa")]);
        let mut stream = masker.stream();
        for _ in 0..100 {
            let shown = stream.push(&"a".repeat(1_000));
            assert!(!shown.contains("aaa"), "{shown}");
            assert!(stream.held.len() <= 2 * LONGEST_IN_STREAM);
        }
        assert!(!stream.finish().contains("aaa"));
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
