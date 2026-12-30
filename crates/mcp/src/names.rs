//! The names a model calls tools by: `mcp__server__tool`.
//!
//! Providers take letters, digits, `_` and `-`, up to 64 of them. Two different things never
//! get the same name, and a name doesn't depend on the order in which servers list things.

use std::collections::{BTreeMap, BTreeSet};

use sha2::{Digest, Sha256};

const MAX_NAME: usize = 64;
const MAX_SERVER: usize = 24;

pub(crate) fn full_name(server: &str, tool: &str) -> String {
    format!("mcp__{server}__{tool}")
}

/// The part for each server, by its configured name.
pub(crate) fn server_parts<'a>(names: impl IntoIterator<Item = &'a str>) -> BTreeMap<String, String> {
    parts(names, MAX_SERVER, true)
}

/// The part for each tool or prompt of one server, by the name the server gives it.
pub(crate) fn tool_parts<'a>(
    server: &str,
    names: impl IntoIterator<Item = &'a str>,
) -> BTreeMap<String, String> {
    parts(names, MAX_NAME - full_name(server, "").len(), false)
}

fn parts<'a>(
    names: impl IntoIterator<Item = &'a str>,
    limit: usize,
    is_server: bool,
) -> BTreeMap<String, String> {
    let names: BTreeSet<&str> = names.into_iter().collect();
    let mut plain: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    for name in names {
        plain.entry(allowed(name, is_server)).or_default().push(name);
    }
    let mut parts = BTreeMap::new();
    for (part, names) in plain {
        for name in &names {
            let fits = !part.is_empty() && part.len() <= limit;
            let part = if fits && (names.len() == 1 || part == *name) {
                part.clone()
            } else {
                let hash = Sha256::digest(name.as_bytes());
                let kept: String = part.chars().take(limit - 7).collect();
                format!("{}_{:02x}{:02x}{:02x}", kept.trim_end_matches('_'), hash[0], hash[1], hash[2])
            };
            parts.insert((*name).to_owned(), part);
        }
    }
    parts
}

/// In a server's part `__` never appears, or the tools of `a__b` would pass for those of `a`.
fn allowed(name: &str, is_server: bool) -> String {
    let mut out = String::with_capacity(name.len());
    for c in name.chars() {
        let c = if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' };
        if !(is_server && c == '_' && out.ends_with('_')) {
            out.push(c);
        }
    }
    if is_server { out.trim_matches('_').to_owned() } else { out }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// CC-793
    #[test]
    fn other_characters_become_underscores() {
        let servers = server_parts(["my.server", "a__b", "_x_"]);
        assert_eq!(servers["my.server"], "my_server");
        assert_eq!(servers["a__b"], "a_b");
        assert_eq!(servers["_x_"], "x");
        assert_eq!(
            full_name("my_server", &tool_parts("my_server", ["do it"])["do it"]),
            "mcp__my_server__do_it"
        );
    }

    /// SAFE-192, AGENT-013, MODEL-116
    #[test]
    fn names_stay_apart_short_and_the_same_in_any_order() {
        let parts = tool_parts("s", ["a.b", "a_b", "a b"]);
        assert_eq!(parts["a_b"], "a_b");
        assert_eq!(parts.values().collect::<BTreeSet<_>>().len(), 3);
        assert_eq!(parts, tool_parts("s", ["a b", "a.b", "a_b"]));

        let long = "x".repeat(80);
        let other = format!("{long}y");
        let parts = tool_parts("server", [long.as_str(), other.as_str(), "日本"]);
        assert_eq!(parts.values().collect::<BTreeSet<_>>().len(), 3);
        for part in parts.values() {
            let name = full_name("server", part);
            assert!(name.len() <= 64 && !part.is_empty(), "{name}");
        }
        assert_ne!(server_parts(["a.b", "a_b"])["a.b"], "a_b");
    }
}
