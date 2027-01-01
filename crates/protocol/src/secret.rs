//! Keys and tokens, and keeping them off the screen, out of the log and out of the session file.

use std::{
    borrow::Cow,
    fmt,
    ops::Range,
    sync::{Arc, PoisonError, RwLock},
};

use zeroize::Zeroize;

use crate::forms::{Forms, with_other_line_ends};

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
    whole: Vec<Form>,
    /// Of the forms that are hidden in parts too.
    parts: Grams,
    in_base64: Grams,
    shortest_part: usize,
    /// There is a value that a command may print, and not only keys of ours.
    of_commands: bool,
}

#[derive(Clone, PartialEq, Eq)]
struct Form {
    text: Secret,
    is_base64: bool,
}

/// Every four bytes in a row, sorted. Ends of lines are left out: programs break long texts where they like.
#[derive(Clone, Default)]
struct Grams(Vec<u32>);

/// Known bytes in a row.
struct Run {
    at: Range<usize>,
    /// Without ends of lines.
    len: usize,
}

impl Default for Known {
    fn default() -> Self {
        Self::hiding_parts_of(SHORTEST_PART)
    }
}

impl Drop for Grams {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

impl Grams {
    fn add(&mut self, forms: &[Secret]) {
        for form in forms {
            let bytes = Secret::new(form.0.replace(['\r', '\n'], ""));
            self.0.extend(bytes.0.as_bytes().windows(GRAM).map(gram));
        }
        self.0.sort_unstable();
        self.0.dedup();
    }

    /// All there are, in order, from four bytes on.
    fn runs(&self, text: &str) -> Vec<Run> {
        let mut runs: Vec<Run> = Vec::new();
        if self.0.is_empty() {
            return runs;
        }
        let mut last = [(0, 0_u8); GRAM];
        let mut goes_on = false;
        let bytes = text.bytes().enumerate().filter(|(_, byte)| !is_line_end(*byte));
        for (count, found) in bytes.enumerate() {
            last.rotate_left(1);
            last[GRAM - 1] = found;
            let is_known =
                count + 1 >= GRAM && self.0.binary_search(&gram(&last.map(|(_, byte)| byte))).is_ok();
            match runs.last_mut().filter(|_| goes_on && is_known) {
                Some(run) => (run.at.end, run.len) = (found.0 + 1, run.len + 1),
                None if is_known => runs.push(Run { at: last[0].0..found.0 + 1, len: GRAM }),
                None => {}
            }
            goes_on = is_known;
        }
        runs
    }
}

fn is_line_end(byte: u8) -> bool {
    matches!(byte, b'\r' | b'\n')
}

/// Where the Base64 ends that goes on at `from`. Its last letter can say something about the value and about what
/// follows it, so no form has it.
fn end_of_base64(text: &str, from: usize) -> usize {
    let is_part = |byte: &u8| byte.is_ascii_alphanumeric() || b"+/-_=".contains(byte);
    from + text.as_bytes()[from..].iter().take_while(|byte| is_part(byte)).count()
}

/// How a form is hidden in parts.
#[derive(Clone, Copy, PartialEq)]
enum Parts {
    No,
    Yes,
    OfBase64,
}

impl Known {
    fn hiding_parts_of(shortest_part: usize) -> Self {
        Self {
            whole: Vec::new(),
            parts: Grams::default(),
            in_base64: Grams::default(),
            shortest_part,
            of_commands: false,
        }
    }

    fn add(&mut self, forms: Vec<Secret>, parts: Parts) {
        match parts {
            Parts::No => {}
            Parts::Yes => self.parts.add(&forms),
            Parts::OfBase64 => self.in_base64.add(&forms),
        }
        let is_base64 = parts == Parts::OfBase64;
        self.whole.extend(forms.into_iter().map(|text| Form { text, is_base64 }));
        self.whole.sort_by(|a, b| (b.text.0.len(), &b.text.0).cmp(&(a.text.0.len(), &a.text.0)));
        self.whole.dedup();
    }

    /// The first byte of what may go on behind the end of the text.
    fn open_part(&self, text: &str) -> usize {
        let end = text.trim_end_matches(['\r', '\n']).len();
        // A line is held back for the next one only when a part of it is hidden already.
        let least = if end < text.len() { self.shortest_part } else { GRAM };
        let start = floor_char_boundary(text, end.saturating_sub(LONGEST_IN_STREAM));
        let tail = &text[start..end];
        let open = self.parts.runs(tail).pop().filter(|run| run.at.end == tail.len());
        let in_base64 = self.in_base64.runs(tail);
        let is_open = |run: &&Run| {
            let is_hidden = run.len >= self.shortest_part;
            run.at.end == tail.len() || is_hidden && end_of_base64(tail, run.at.end) == tail.len()
        };
        let open = open.iter().chain(in_base64.iter().filter(is_open)).filter(|run| run.len >= least);
        let from = open.map(|run| start + run.at.start).min();
        from.map_or(text.len(), |from| floor_char_boundary(text, from))
    }

    /// Parts of the forms, wherever they were cut.
    fn parts(&self, text: &str) -> Vec<Range<usize>> {
        let of_base64 = self.in_base64.runs(text).into_iter().map(|run| (run, true));
        let runs = self.parts.runs(text).into_iter().map(|run| (run, false)).chain(of_base64);
        let long = runs.filter(|(run, _)| run.len >= self.shortest_part);
        long.map(|(run, is_base64)| {
            let end = if is_base64 { end_of_base64(text, run.at.end) } else { run.at.end };
            floor_char_boundary(text, run.at.start)..ceil_char_boundary(text, end)
        })
        .collect()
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
        let is_new = |secret: &Secret| {
            secret.0.len() >= SHORTEST_KNOWN && !now.whole.iter().any(|form| form.text == *secret)
        };
        let more: Vec<Secret> = more.into_iter().filter(is_new).collect();
        if !more.is_empty() {
            let mut known = self.known.write().unwrap_or_else(PoisonError::into_inner);
            Arc::make_mut(&mut known).add(more, Parts::No);
        }
    }

    /// For the output of a command that has these values. It is meant for nobody else, so it hides
    /// them whatever their length, and parts of them too: text that is garbled there hurts less than
    /// a password that is seen.
    pub fn of_command<'a>(known: impl IntoIterator<Item = &'a Secret>) -> Self {
        let mut all = Known::hiding_parts_of(SHORTEST_KNOWN);
        all.of_commands = true;
        for secret in known {
            // Of a very short one every other word would be a form.
            let long = |forms: Vec<Secret>| -> Vec<Secret> {
                forms.into_iter().filter(|form| form.0.len() >= GRAM).collect()
            };
            for value in with_other_line_ends(secret.expose()) {
                let Forms { like_text, in_base64, in_hex } = Forms::of(value.expose());
                all.add(long([like_text, in_hex].concat()), Parts::Yes);
                all.add(long(in_base64), Parts::OfBase64);
                let whole =
                    [value.expose(), value.expose().trim()].into_iter().filter(|text| !text.is_empty());
                all.add(whole.map(Secret::new).collect(), Parts::Yes);
            }
            // Each line can be printed by itself.
            all.add(long(secret.expose().lines().map(Secret::new).collect()), Parts::No);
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
        let long = |forms: Vec<Secret>| -> Vec<Secret> {
            forms.into_iter().filter(|form| form.0.len() >= SHORTEST_KNOWN).collect()
        };
        let mut known = self.known.write().unwrap_or_else(PoisonError::into_inner);
        let new = Arc::make_mut(&mut known);
        new.of_commands = true;
        for value in with_other_line_ends(value) {
            let Forms { like_text, in_base64, in_hex } = Forms::of(value.expose());
            // Parts of it may be ordinary words, as in `postgres://user:password@localhost`.
            new.add(long([like_text, vec![value]].concat()), Parts::No);
            new.add(long(in_hex), Parts::Yes);
            new.add(long(in_base64), Parts::OfBase64);
        }
        if value.contains(['\r', '\n']) {
            let words = value.split_whitespace().filter(|word| word.len() >= LONG_WORD);
            new.add(words.map(Secret::new).collect(), Parts::No);
        }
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
            // Lines stay lines.
            for line in text[span.start + kind..span.end].split_inclusive(['\r', '\n']) {
                let ends = line.trim_end_matches(['\r', '\n']);
                out.push_str(if ends.is_empty() { "" } else { "[hidden]" });
                out.push_str(&line[ends.len()..]);
            }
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
        for Form { text: form, is_base64 } in &self.whole {
            let ends = text.match_indices(form.expose()).map(|(at, found)| (at, at + found.len()));
            spans.extend(ends.map(|(at, end)| at..if *is_base64 { end_of_base64(text, end) } else { end }));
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
        let longest = known.whole.first().map_or(0, |form| form.text.expose().len());
        let reach = longest.clamp(BLINK_PREFIX + 1, LONGEST_IN_STREAM);
        let start = floor_char_boundary(text, text.len().saturating_sub(reach));
        for (at, _) in text[start..].char_indices().map(|(at, c)| (start + at, c)) {
            if at >= from {
                break;
            }
            let end = &text[at..];
            let begins =
                |form: &Form| form.text.expose().len() > end.len() && form.text.expose().starts_with(end);
            if begins_blink_key(end) || known.whole.iter().any(begins) {
                from = at;
                break;
            }
        }
        // What is hidden already can go on, as the end of its Base64 does.
        let spans = known.spans(text);
        from = spans.last().filter(|span| span.end == text.len()).map_or(from, |span| span.start.min(from));
        // Of an endless one enough is kept to know the rest of it.
        if text.len() - from >= LONGEST_IN_STREAM && growing_key.is_none() {
            return floor_char_boundary(text, text.len() - LONGEST_IN_STREAM / 2);
        }
        // A known secret that is whole but overlaps the cut stays with it.
        match spans.into_iter().find(|span| span.start < from && from < span.end) {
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

    /// F-0690. Programs end lines in their own way, and `base64` ends them where it likes.
    #[test]
    fn a_value_of_several_lines_is_hidden_to_its_last_letter() {
        const LINES: &str = "-- first line --\nsecond one\nthird";
        let in_base64 = "LS0gZmlyc3QgbGluZSAtLQpzZWNvbmQgb25lCnRoaXJk";
        let learned = Masker::default();
        learned.learn(&Secret::new(LINES));
        let own = Masker::of_command([&Secret::new(LINES)]);
        let with_returns = LINES.replace('\n', "\r\n");
        for masker in [&learned, &own] {
            for (text, hidden) in [
                (LINES, "[hidden]\n[hidden]\n[hidden]"),
                (&*with_returns, "[hidden]\r\n[hidden]\r\n[hidden]"),
                (&*LINES.replace('\n', "\\n"), "[hidden]"),
                (&*LINES.replace(' ', "%20").replace('\n', "%0D%0A"), "[hidden]"),
                (in_base64, "[hidden]"),
                (&*format!("{}\n{}", &in_base64[..40], &in_base64[40..]), "[hidden]\n[hidden]"),
            ] {
                assert_eq!(masker.mask(&format!("<{text}> third")), {
                    let alone = if std::ptr::eq(masker, &own) { "[hidden]" } else { "third" };
                    format!("<{hidden}> {alone}")
                });
                for size in 1..text.len() {
                    let mut stream = masker.stream();
                    let pieces =
                        text.as_bytes().chunks(size).map(|piece| std::str::from_utf8(piece).unwrap());
                    let mut out: String = pieces.map(|piece| stream.push(piece)).collect();
                    out.push_str(&stream.push(">"));
                    assert_eq!(out + &stream.finish(), format!("{hidden}>"), "{text} in pieces of {size}");
                }
            }
        }
        // A file with the line ends of Windows, read as it is or by a program that changes them.
        let windows = Masker::default();
        windows.learn(&Secret::new(&*with_returns));
        assert_eq!(windows.mask(LINES), "[hidden]\n[hidden]\n[hidden]");
    }

    /// The last letter of Base64 says something about the value too, and what follows says how long it is.
    #[test]
    fn base64_is_hidden_to_its_end() {
        let masker = Masker::default();
        masker.learn(&Secret::new("hunter2!"));
        let user = "key: dXNlcjpodW50ZXIyIQ==, and more";
        assert!(!masker.mask(user).contains("IQ"), "{}", masker.mask(user));
        for text in ["aHVudGVyMiE=", "aHVudGVyMiEgYW5kIG1vcmU="] {
            let mut stream = masker.stream();
            let mut out: String = text.chars().map(|letter| stream.push(&letter.to_string())).collect();
            out.push_str(&stream.push(" end"));
            assert_eq!(out + &stream.finish(), "[hidden] end", "{text}");
        }
    }

    /// Who prints nothing of the value doesn't wait for more.
    #[test]
    fn a_line_waits_for_the_next_one_only_when_it_is_hidden() {
        let masker = Masker::of_command([&Secret::new("sk_live_51HxQw7zPq")]);
        let mut stream = masker.stream();
        assert_eq!(stream.push("the server is _live\n"), "the server is _live\n");
        assert_eq!(stream.push("sk_live_5\n"), "");
        assert_eq!(stream.push("1HxQw7zPq\n"), "");
        assert_eq!(stream.push("ready\n"), "[hidden]\n[hidden]\nready\n");
    }

    /// F-0690. The output of the one command that has the value.
    #[test]
    fn the_command_that_has_it_can_not_show_a_part_of_it() {
        let own = |value: &str| Masker::of_command([&Secret::new(value)]);
        let masker = own("sk_live_51HxQw7zPq");
        assert_eq!(masker.mask("sk_live_5\n1HxQw7zPq"), "[hidden]\n[hidden]");
        assert_eq!(masker.mask("73 6b 5f 6c 69 76 65 5f  35 31 48"), "[hidden][hidden]");
        assert_eq!(masker.mask("nothing of it"), "nothing of it");
        assert_eq!(own("admin").mask("user admin, YWRtaW4="), "user [hidden], [hidden]");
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
