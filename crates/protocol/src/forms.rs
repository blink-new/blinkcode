//! What a secret looks like when a program doesn't print it as it is.

use std::fmt::Write;

use crate::Secret;

/// How common tools write a value. The same form may come twice.
pub(crate) struct Forms {
    /// In an address and in JSON, where most letters stay what they are.
    pub like_text: Vec<Secret>,
    /// As a part of something longer too. Without the last letter where that says something about what follows.
    pub in_base64: Vec<Secret>,
    pub in_hex: Vec<Secret>,
}

/// The value as it is, and with the other ends of lines: programs print `\n` where a file has `\r\n`, and the
/// other way round.
pub(crate) fn with_other_line_ends(value: &str) -> Vec<Secret> {
    let mut all = vec![value.to_owned()];
    if value.contains(['\r', '\n']) {
        let plain = value.replace("\r\n", "\n").replace('\r', "\n");
        all.extend([plain.replace('\n', "\r\n"), plain]);
        all.dedup();
    }
    all.into_iter().map(Secret::new).collect()
}

impl Forms {
    pub fn of(value: &str) -> Self {
        let bytes = value.as_bytes();
        let in_address = in_address(value);
        let like_text =
            [lower_escapes(&in_address), in_address.replace("%20", "+"), in_address, in_json(value)];
        let (mut in_base64, mut in_hex) = (Vec::new(), Vec::new());
        for alphabet in [STANDARD, FOR_ADDRESSES] {
            in_base64.extend((0..3).map(|before| base64(bytes, before, alphabet)));
        }
        // `xxd -p`, `od -tx1` and `xxd`, which starts a pair at any byte.
        let hex = |between: fn(usize) -> bool| {
            bytes.iter().enumerate().fold(String::new(), |mut text, (at, byte)| {
                let space = if at > 0 && between(at) { " " } else { "" };
                let _ = write!(text, "{space}{byte:02x}");
                text
            })
        };
        for hex in [hex(|_| false), hex(|_| true), hex(|at| at % 2 == 0), hex(|at| at % 2 == 1)] {
            in_hex.push(hex.to_uppercase());
            in_hex.push(hex);
        }
        let secrets = |texts: Vec<String>| texts.into_iter().map(Secret::new).collect();
        Self { like_text: secrets(like_text.into()), in_base64: secrets(in_base64), in_hex: secrets(in_hex) }
    }
}

const STANDARD: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
const FOR_ADDRESSES: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

/// The letters that say something about nothing but the value, when `before` bytes stand in
/// front of it: `user:` does in the header of a basic sign-in.
fn base64(bytes: &[u8], before: usize, alphabet: &[u8; 64]) -> String {
    let bit = |at: usize| (bytes[at / 8] >> (7 - at % 8)) & 1;
    let first = (6 - before * 8 % 6) % 6;
    (first..)
        .step_by(6)
        .take_while(|from| from + 6 <= bytes.len() * 8)
        .map(|from| (from..from + 6).fold(0, |six, at| six << 1 | bit(at)))
        .map(|six| char::from(alphabet[usize::from(six)]))
        .collect()
}

fn in_address(value: &str) -> String {
    let mut text = String::new();
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            text.push(char::from(byte));
        } else {
            let _ = write!(text, "%{byte:02X}");
        }
    }
    text
}

fn lower_escapes(text: &str) -> String {
    let mut parts = text.split('%');
    let mut lower = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let (code, rest) = part.split_at(part.len().min(2));
        lower.push('%');
        lower.push_str(&code.to_ascii_lowercase());
        lower.push_str(rest);
    }
    lower
}

fn in_json(value: &str) -> String {
    let quoted = serde_json::to_string(value).unwrap_or_default();
    quoted.get(1..quoted.len().saturating_sub(1)).unwrap_or_default().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// F-0690
    #[test]
    fn the_forms_are_those_of_the_usual_tools() {
        let all = |value: &str| {
            let Forms { like_text, in_base64, in_hex } = Forms::of(value);
            [like_text, in_base64, in_hex].concat()
        };
        let has =
            |value: &str, form: &str| assert!(all(value).iter().any(|one| one.expose() == form), "{form}");
        // `printf %s "$K" | base64`, with one and with two bytes in front of it.
        for form in ["c2tfbGl2ZV8x", "NrX2xpdmVfM", "za19saXZlXz"] {
            has("sk_live_1", form);
        }
        has("\u{fb}\u{f0}?", "w7vDsD");
        has("\u{3ff}\u{3ff}", "z7_Pv");
        has("a b/ü", "a%20b%2F%C3%BC");
        has("a b/ü", "a%20b%2f%c3%bc");
        has("a b/ü", "a+b%2F%C3%BC");
        has("a\"b\nc", "a\\\"b\\nc");
        has("key!", "6b657921");
        has("Key!", "4B657921");
        has("key!", "6b 65 79 21");
        has("key!", "6b65 7921");
        has("key!", "6b 6579 21");
        assert!(all("").iter().all(|form| form.expose().is_empty()));
    }
}
