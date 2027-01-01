//! `${NAME}` in the entry of an MCP server.

use std::collections::BTreeSet;

use serde_json::Value;

/// Every variable an entry reads, for the question whether it may run.
pub fn names_in(definition: &Value) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    let mut waiting = vec![definition];
    while let Some(value) = waiting.pop() {
        match value {
            Value::String(text) => names.extend(pieces(text).into_iter().filter_map(|piece| match piece {
                Piece::Variable { name, .. } if !name.ends_with("_PROJECT_DIR") => Some(name.to_owned()),
                _ => None,
            })),
            Value::Array(items) => waiting.extend(items),
            Value::Object(map) => waiting.extend(map.values()),
            _ => {}
        }
    }
    names
}

pub enum Piece<'a> {
    Text(&'a str),
    /// `${secret:…}`: a key that is kept somewhere else.
    Key(&'a str),
    Variable {
        name: &'a str,
        default: Option<&'a str>,
    },
}

pub fn pieces(text: &str) -> Vec<Piece<'_>> {
    let mut pieces = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("${") {
        let Some(length) = rest[start..].find('}') else { break };
        let inside = &rest[start + 2..start + length];
        let (name, default) =
            inside.split_once(":-").map_or((inside, None), |(name, default)| (name, Some(default)));
        let valid = !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        pieces.push(Piece::Text(&rest[..start]));
        pieces.push(if let Some(key) = inside.strip_prefix("secret:") {
            Piece::Key(key)
        } else if valid {
            Piece::Variable { name, default }
        } else {
            Piece::Text(&rest[start..=start + length])
        });
        rest = &rest[start + length + 1..];
    }
    pieces.push(Piece::Text(rest));
    pieces
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_review_names_every_variable_an_entry_reads() {
        let entry =
            json!({"url": "https://${HOST}/", "headers": {"a": ["${A:-b}"]}, "x": "${CLAUDE_PROJECT_DIR}"});
        assert_eq!(names_in(&entry).into_iter().collect::<Vec<_>>(), ["A", "HOST"]);
    }
}
