//! From the text a model wrote to the arguments a tool gets.

use serde_json::{Map, Value};

/// Reads the arguments of a tool call as a JSON object.
///
/// Mistakes with only one possible meaning are repaired: a code fence around the object, a
/// comma before a closing bracket, a raw line break inside a string, half of an emoji, the
/// object written twice or as a string. Anything else is an error for the model to fix.
pub fn parse_arguments(raw: &str) -> Result<Value, String> {
    let text = without_fence(raw.trim());
    if text.is_empty() || text == "null" {
        return Ok(Value::Object(Map::new()));
    }
    let first_error = match read(text) {
        Ok(object) => return Ok(object),
        Err(error) => error,
    };
    read(&mend(text)).map_err(|_| first_error)
}

/// Whether a provider that parses what it is sent would accept this text.
pub(crate) fn is_json_object(raw: &str) -> bool {
    matches!(serde_json::from_str(raw), Ok(Value::Object(_)))
}

fn read(text: &str) -> Result<Value, String> {
    let mut objects: Vec<Value> = Vec::new();
    for value in serde_json::Deserializer::from_str(text).into_iter::<Value>() {
        let value = value.map_err(|error| format!("{error}{}", near(text, &error)))?;
        // A stray `{}` beside the real object says nothing.
        if value.as_object().is_none_or(|object| !object.is_empty()) {
            objects.push(value);
        }
    }
    objects.dedup();
    match objects.len() {
        0 => Ok(Value::Object(Map::new())),
        1 => match objects.remove(0) {
            object @ Value::Object(_) => Ok(object),
            Value::String(inner) => match serde_json::from_str(&inner) {
                Ok(object @ Value::Object(_)) => Ok(object),
                _ => Err("the arguments are text, not a JSON object".into()),
            },
            other => Err(format!("the arguments are {}, not a JSON object", kind(&other))),
        },
        count => Err(format!("there are {count} different JSON values instead of one object")),
    }
}

fn kind(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "true or false",
        Value::Number(_) => "a number",
        Value::String(_) => "text",
        Value::Array(_) => "a list",
        Value::Object(_) => "an object",
    }
}

/// The text just before the mistake, which is what the model needs to find it.
fn near(text: &str, error: &serde_json::Error) -> String {
    let line_start: usize =
        text.split_inclusive('\n').take(error.line().saturating_sub(1)).map(str::len).sum();
    let mut end = (line_start + error.column()).min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let start = text[..end].char_indices().rev().nth(39).map_or(0, |(at, _)| at);
    format!(", after `{}`", &text[start..end])
}

fn without_fence(text: &str) -> &str {
    let Some(inner) = text.strip_prefix("```").and_then(|rest| rest.strip_suffix("```")) else {
        return text;
    };
    inner.strip_prefix("json").unwrap_or(inner).trim()
}

/// Escapes raw control characters inside strings, replaces half surrogate pairs, and drops a
/// comma before a closing bracket.
fn mend(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    let mut rest = text;
    let mut in_string = false;
    while let Some(next) = rest.chars().next() {
        let mut taken = next.len_utf8();
        match next {
            '\\' if in_string => {
                taken = escape_length(rest);
                if is_half_pair(&rest[..taken]) {
                    out.push_str("\\ufffd");
                } else {
                    out.push_str(&rest[..taken]);
                }
            }
            '"' => {
                in_string = !in_string;
                out.push(next);
            }
            '\n' if in_string => out.push_str("\\n"),
            '\r' if in_string => out.push_str("\\r"),
            '\t' if in_string => out.push_str("\\t"),
            control if in_string && control < ' ' => {
                out.push_str(&format!("\\u{:04x}", control as u32));
            }
            ',' if !in_string && rest[1..].trim_start().starts_with(['}', ']']) => {}
            other => out.push(other),
        }
        rest = &rest[taken..];
    }
    out
}

/// The length of the escape at the start, with both halves of a surrogate pair taken as one.
fn escape_length(text: &str) -> usize {
    let Some(first) = unit(text) else {
        return 1 + text[1..].chars().next().map_or(0, char::len_utf8);
    };
    let paired = (0xD800..0xDC00).contains(&first)
        && unit(&text[6..]).is_some_and(|second| (0xDC00..0xE000).contains(&second));
    if paired { 12 } else { 6 }
}

fn is_half_pair(escape: &str) -> bool {
    escape.len() == 6 && unit(escape).is_some_and(|unit| (0xD800..0xE000).contains(&unit))
}

/// The number in a `\uXXXX` at the start.
fn unit(text: &str) -> Option<u32> {
    let digits = text.strip_prefix("\\u")?.get(..4)?;
    if !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(digits, 16).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn ok(raw: &str, expected: Value) {
        assert_eq!(parse_arguments(raw), Ok(expected), "for {raw:?}");
    }

    /// MODEL-093
    #[test]
    fn nothing_means_no_arguments() {
        for raw in ["", "  ", "null", "{}", " {} "] {
            ok(raw, json!({}));
        }
    }

    /// MODEL-101, MODEL-004
    #[test]
    fn repairs_with_one_meaning_are_made() {
        ok("```json\n{\"path\":\"a\"}\n```", json!({"path": "a"}));
        ok("```{\"path\":\"a\"}```", json!({"path": "a"}));
        ok(r#"{"path":"a",}"#, json!({"path": "a"}));
        ok(r#"{"paths":["a","b", ], "x": ",}" , }"#, json!({"paths": ["a", "b"], "x": ",}"}));
        ok("{\"text\":\"one\ntwo\tthree\u{1}\"}", json!({"text": "one\ntwo\tthree\u{1}"}));
        ok(r#"{"text":"a\ud83d"}"#, json!({"text": "a\u{fffd}"}));
        ok(r#"{"text":"\ude00 \ud83d\ude00"}"#, json!({"text": "\u{fffd} 😀"}));
    }

    /// MODEL-003
    #[test]
    fn whole_surrogate_pairs_stay() {
        ok(r#"{"text":"\ud83d\ude00"}"#, json!({"text": "😀"}));
        ok("{\"text\":\"\\ud83d\\ude00\n\"}", json!({"text": "😀\n"}));
    }

    /// MODEL-094, MODEL-095, MODEL-096
    #[test]
    fn doubled_and_wrapped_objects_are_read_once() {
        ok(r#""{\"path\":\"a\"}""#, json!({"path": "a"}));
        ok(r#"{"path":"a"}{"path":"a"}"#, json!({"path": "a"}));
        ok(r#"{}{"path":"a"}"#, json!({"path": "a"}));
        ok(r#"{"path":"a"}{}"#, json!({"path": "a"}));
    }

    /// MODEL-101, MODEL-080, MODEL-109, MODEL-020
    #[test]
    fn a_guess_is_never_made() {
        for raw in [
            r#"{path: 'a.txt'}"#,
            r#"{"cmd":"echo "hi""}"#,
            r#"{"path":"a"}{"path":"b"}"#,
            r#"{"content":"fn main() {"#,
            r#"{"timeout": NaN}"#,
            r#"["a"]"#,
            r#""just text""#,
            "7",
            &"[".repeat(100_000),
        ] {
            assert!(parse_arguments(raw).is_err(), "accepted {raw:.60?}");
        }
    }

    #[test]
    fn the_error_shows_the_place() {
        let error = parse_arguments("{\"a\": 1,\n \"path\": é}").unwrap_err();
        assert!(error.contains("line 2") && error.contains("\"path\":"), "{error}");
    }

    #[test]
    fn mending_never_panics_on_odd_escapes() {
        for raw in [r#"{"a":"\"#, r#"{"a":"\u"#, r#"{"a":"\u12é4"}"#, r#"{"a":"\é"}"#, "\\", "\"\\"] {
            parse_arguments(raw).ok();
        }
    }
}
