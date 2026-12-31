//! Writes what the judge gets to see. Whatever has to be seen in full goes through [`Pen::all`],
//! which notices every gap: a judge must not say yes to something it was shown only in part.

use blinkcode_config::find_secrets;

const KEY: &str = "(a key)";
/// Real keys are longer. A shorter value can be the name of a program.
const SHORTEST_KEY: usize = 20;

/// Remembers whether anything is missing in what it wrote.
#[derive(Debug, Default)]
pub(crate) struct Pen {
    has_gaps: bool,
    hid_a_key: bool,
}

impl Pen {
    /// Something that runs, or says what runs.
    pub fn all(&mut self, text: &str, longest: usize) -> String {
        let (shown, only_keys) = without_keys(text);
        self.hid_a_key |= shown != text;
        let shown = visible(&shown);
        if !only_keys || shown.len() > longest {
            self.has_gaps = true;
        }
        cut(&shown, longest)
    }

    /// A name inside a sentence of ours, between marks it can't close.
    pub fn name(&mut self, text: &str, longest: usize) -> String {
        format!("`{}`", self.all(text, longest).replace(['`', '\n', '\t'], " "))
    }

    /// Somebody left something out.
    pub fn gap(&mut self) {
        self.has_gaps = true;
    }

    pub fn has_gaps(&self) -> bool {
        self.has_gaps
    }

    /// Whether `(a key)` stands somewhere in place of other letters.
    pub fn hid_a_key(&self) -> bool {
        self.hid_a_key
    }
}

/// Something beside the call, where a part is enough.
pub(crate) fn part(text: &str, longest: usize) -> String {
    cut(&visible(&without_keys(text).0), longest)
}

/// The text without keys, and whether nothing was taken out but letters that do nothing. What
/// counts as a key is decided elsewhere and can be wrong, so here it is looked at once more.
fn without_keys(text: &str) -> (String, bool) {
    let (mut shown, mut done, mut only_keys) = (String::with_capacity(text.len()), 0, true);
    for range in find_secrets(text) {
        let found = &text[range.clone()];
        shown.push_str(&text[done..range.start]);
        done = range.end;
        if is_idle(found) && !is_used_as_program(text, range.start, found) {
            shown.push_str(KEY);
            continue;
        }
        only_keys = false;
        if !found.contains(char::is_whitespace) {
            shown.push_str(KEY);
            continue;
        }
        // A block of lines: only those that can't be anything but a key are taken out.
        for line in found.split_inclusive('\n') {
            let is_key = line.trim().len() >= SHORTEST_KEY && line.trim().bytes().all(is_base64);
            shown.push_str(if is_key { "(a key)\n" } else { line });
        }
    }
    shown.push_str(&text[done..]);
    (shown, only_keys)
}

/// Letters no shell and no file system does anything with.
fn is_idle(text: &str) -> bool {
    text.bytes().all(|b| b.is_ascii_alphanumeric() || b"_-+=.~".contains(&b)) && !text.contains("..")
}

fn is_base64(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || b"+/=".contains(&byte)
}

/// In `secret=python3.12; $secret x.py` what looks like a password is what runs.
fn is_used_as_program(text: &str, at: usize, value: &str) -> bool {
    let before = text[..at].trim_end_matches(['"', '\'']).strip_suffix('=').unwrap_or_default();
    let name = before.rsplit(|c: char| !c.is_ascii_alphanumeric() && c != '_').next().unwrap_or_default();
    value.len() < SHORTEST_KEY
        && !name.is_empty()
        && (text.contains(&format!("${name}")) || text.contains(&format!("${{{name}")))
}

/// Letters nobody can see are written out.
fn visible(text: &str) -> String {
    let unseen = |c: char| {
        matches!(c, '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}' | '\u{fe00}'..='\u{fe0f}' | '\u{feff}' | '\u{e0000}'..='\u{e01ef}')
            || c.is_control() && !matches!(c, '\n' | '\t')
    };
    if !text.contains(unseen) {
        return text.to_owned();
    }
    text.chars()
        .map(|c| if unseen(c) { format!("\\u{{{:x}}}", u32::from(c)) } else { c.to_string() })
        .collect()
}

/// Keeps the start and the end, and says how much is missing.
fn cut(text: &str, longest: usize) -> String {
    if text.len() <= longest {
        return text.to_owned();
    }
    let mut head = longest * 2 / 3;
    while !text.is_char_boundary(head) {
        head -= 1;
    }
    let mut tail = text.len() - longest / 3;
    while !text.is_char_boundary(tail) {
        tail += 1;
    }
    format!("{} ({} letters left out here) {}", &text[..head], tail - head, &text[tail..])
}
