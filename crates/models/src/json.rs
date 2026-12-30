//! Reading JSON from strangers: a missing field, a null and a wrong type are all "not there",
//! and half an emoji is no reason to give up.

use std::borrow::Cow;

use serde_json::Value;

pub(crate) trait Read {
    /// A value under a path such as `usage.cost`.
    fn at(&self, path: &str) -> Option<&Value>;
    fn text(&self, path: &str) -> Option<&str>;
    fn list(&self, path: &str) -> Option<&[Value]>;
    /// A count, also when it is written as text or as `1200.0`. Never negative.
    fn count(&self) -> Option<u64>;
}

impl Read for Value {
    fn at(&self, path: &str) -> Option<&Value> {
        let found = path.split('.').try_fold(self, |value, name| value.get(name))?;
        (!found.is_null()).then_some(found)
    }

    fn text(&self, path: &str) -> Option<&str> {
        self.at(path)?.as_str()
    }

    fn list(&self, path: &str) -> Option<&[Value]> {
        self.at(path)?.as_array().map(Vec::as_slice)
    }

    fn count(&self) -> Option<u64> {
        if let Some(count) = self.as_u64() {
            return Some(count);
        }
        let number = self.as_f64().or_else(|| self.as_str()?.trim().parse().ok())?;
        // Beyond this a float can't hold a count, and nothing real is this large.
        (0.0..9e15).contains(&number).then_some(number as u64)
    }
}

/// Where `\uD800` to `\uDFFF` stands alone in a piece of JSON, `replace` says what goes there.
/// Some servers cut text by UTF-16 units, which leaves half of an emoji in each of two events.
fn replace_lone_surrogates(json: &str, replace: impl Fn(u16) -> char) -> Option<String> {
    let bytes = json.as_bytes();
    let unit = |at: usize| {
        let digits = bytes.get(at..at + 6).filter(|escape| escape.starts_with(b"\\u"))?;
        // `from_str_radix` would accept a sign.
        digits[2..].iter().all(u8::is_ascii_hexdigit).then_some(())?;
        u16::from_str_radix(std::str::from_utf8(&digits[2..]).ok()?, 16).ok()
    };
    let mut out: Option<String> = None;
    let (mut copied, mut at) = (0, 0);
    while let Some(found) = memchr::memchr(b'\\', &bytes[at..]) {
        at += found;
        match unit(at) {
            Some(0xD800..=0xDBFF) if matches!(unit(at + 6), Some(0xDC00..=0xDFFF)) => at += 12,
            Some(lone @ 0xD800..=0xDFFF) => {
                let out = out.get_or_insert_with(|| String::with_capacity(json.len()));
                out.push_str(&json[copied..at]);
                out.push(replace(lone));
                at += 6;
                copied = at;
            }
            _ => at = (at + 2).min(bytes.len()),
        }
    }
    let mut out = out?;
    out.push_str(&json[copied..]);
    Some(out)
}

pub(crate) fn has_lone_surrogate(json: &str) -> bool {
    replace_lone_surrogates(json, |_| char::REPLACEMENT_CHARACTER).is_some()
}

pub(crate) fn without_lone_surrogates(json: &str) -> String {
    replace_lone_surrogates(json, |_| char::REPLACEMENT_CHARACTER).unwrap_or_else(|| json.to_owned())
}

/// Halves travel through the JSON reader as letters of a private area nobody writes in.
const PRIVATE: u32 = 0x10_0000;

/// Reads the JSON of one event. The flag says that there are halves in it, to be put together
/// by [`Halves`].
pub(crate) fn parse(data: &[u8]) -> Result<(Value, bool), serde_json::Error> {
    let first = match serde_json::from_slice(data) {
        Ok(value) => return Ok((value, false)),
        Err(error) => error,
    };
    let mended = std::str::from_utf8(data).ok().and_then(|text| {
        replace_lone_surrogates(text, |unit| {
            char::from_u32(PRIVATE + u32::from(unit)).unwrap_or(char::REPLACEMENT_CHARACTER)
        })
    });
    match mended {
        Some(text) => serde_json::from_str(&text).map(|value| (value, true)),
        None => Err(first),
    }
}

/// Puts an emoji together whose halves came in two events.
#[derive(Debug, Default)]
pub(crate) struct Halves {
    active: bool,
    held: Option<u16>,
}

impl Halves {
    /// `halves` is the flag of [`parse`]. Until the first one comes, text passes untouched.
    pub fn join<'a>(&mut self, text: &'a str, halves: bool) -> Cow<'a, str> {
        self.active |= halves;
        if !self.active {
            return Cow::Borrowed(text);
        }
        let mut out = String::with_capacity(text.len());
        for c in text.chars() {
            let unit = u32::from(c).checked_sub(PRIVATE).and_then(|unit| u16::try_from(unit).ok());
            let unit = unit.filter(|unit| (0xD800..=0xDFFF).contains(unit));
            match (self.held.take(), unit) {
                (Some(high), Some(low @ 0xDC00..=0xDFFF)) => {
                    out.extend(
                        char::decode_utf16([high, low]).map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER)),
                    );
                }
                (before, unit) => {
                    out.extend(before.map(|_| char::REPLACEMENT_CHARACTER));
                    match unit {
                        Some(high @ 0xD800..=0xDBFF) => self.held = Some(high),
                        Some(_) => out.push(char::REPLACEMENT_CHARACTER),
                        None => out.push(c),
                    }
                }
            }
        }
        Cow::Owned(out)
    }

    /// The stream has ended; a half that is still waiting stays half.
    pub fn finish(&mut self) -> Option<&'static str> {
        self.held.take().map(|_| "\u{FFFD}")
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// MODEL-188
    #[test]
    fn odd_numbers_are_read_or_ignored() {
        for (value, count) in [
            (json!(1200), Some(1200)),
            (json!("1200"), Some(1200)),
            (json!(1200.0), Some(1200)),
            (json!(-1), None),
            (json!(null), None),
            (json!("many"), None),
            (json!({}), None),
        ] {
            assert_eq!(value.count(), count, "{value}");
        }
        let huge: Value = serde_json::from_str("18446744073709551616").unwrap();
        assert_eq!(huge.count(), None);
    }

    #[test]
    fn null_is_not_there() {
        let value = json!({"a": {"b": "c"}, "n": null});
        assert_eq!(
            (value.text("a.b"), value.at("n"), value.at("a.x"), value.list("a")),
            (Some("c"), None, None, None)
        );
    }

    /// MODEL-003, MODEL-004
    #[test]
    fn an_emoji_cut_in_two_events_is_whole_again() {
        let mut halves = Halves::default();
        let mut all = String::new();
        for event in [r#""a\ud83d""#, r#""""#, r#""\ude00b \\ud83d""#, r#""\ud83dx\ude00""#, r#""\ud83d""#] {
            let (value, flag) = parse(event.as_bytes()).unwrap();
            all.push_str(&halves.join(value.as_str().unwrap(), flag));
        }
        all.extend(halves.finish());
        assert_eq!(all, "a😀b \\ud83d\u{FFFD}x\u{FFFD}\u{FFFD}");
        assert!(parse(b"{\"a\":").is_err() && parse(b"\"\xff\"").is_err());
        assert_eq!(parse(r#""\ud83d\ude00""#.as_bytes()).unwrap(), (json!("😀"), false));
    }

    /// MODEL-020
    #[test]
    fn a_very_deep_value_is_an_error_and_not_a_crash() {
        assert!(parse(&[b'['; 100_000]).is_err());
    }
}
