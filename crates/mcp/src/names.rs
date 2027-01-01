//! The names a model calls tools by: `mcp__server__tool`.
//!
//! Providers take letters, digits, `_` and `-`, up to 64 of them. Two different things never
//! get the same name, and a name doesn't depend on the order in which servers list things. Rules are
//! written with the whole name, which [`McpName`](blinkcode_protocol::McpName) knows.

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use blinkcode_protocol::McpName;
use sha2::{Digest, Sha256};

use crate::{Scope, ServerEntry, offer::Offer};

const MAX_NAME: usize = 64;
/// Most names of plugins with their server fit, and a tool has as much room.
const MAX_SERVER: usize = 32;
/// What it was until 0.1.5. Names from then stand in sessions and rules.
const MAX_BEFORE: usize = 24;
/// Letters of a hash. The long one is for two servers whose short ones are the same, which nobody meets by chance.
const HASH: usize = 6;
const LONG_HASH: usize = 16;

pub(crate) fn full_name(server: &str, tool: &str) -> String {
    format!("mcp__{server}__{tool}")
}

/// The part for each server, by its configured name. It depends on that name alone: a server that comes
/// later changes nothing for the others, and can't get the name of one that was allowed.
pub(crate) fn server_parts<'a>(
    servers: impl IntoIterator<Item = (&'a str, Scope)>,
) -> BTreeMap<String, String> {
    let servers: BTreeMap<&str, Scope> = servers.into_iter().collect();
    let mut by_part: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    for (name, scope) in servers {
        let part = whole_part(name, scope).unwrap_or_else(|| cut_part(name, HASH));
        by_part.entry(part).or_default().push(name);
    }
    let mut parts = BTreeMap::new();
    for (part, names) in by_part {
        let is_alone = names.len() == 1;
        for name in names {
            let part = if is_alone { part.clone() } else { cut_part(name, LONG_HASH) };
            parts.insert(name.to_owned(), part);
        }
    }
    parts
}

/// The name that Claude Code has for a server, where it fits and can be no other one: for the server of a plugin
/// `plugin_<plugin>_<server>`, when no `_` in the two names leaves open where one ends.
fn whole_part(name: &str, scope: Scope) -> Option<String> {
    let is_plain =
        |name: &str| !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    let part = if scope == Scope::Plugin {
        let (plugin, server) = name.split_once(':')?;
        (is_plain(plugin) && is_plain(server)).then(|| format!("plugin_{plugin}_{server}"))?
    } else {
        let is_whole = without_double(&allowed(name)) == name && !name.is_empty();
        (is_whole && !has_hash(name) && !name.starts_with("plugin_")).then(|| name.to_owned())?
    };
    (part.len() <= MAX_SERVER).then_some(part)
}

/// Every other name with six letters that only it has. In the part of a server `__` never appears, or the tools of
/// `a__b` would pass for those of `a`.
fn cut_part(name: &str, hash: usize) -> String {
    with_hash(&without_double(&allowed(name)), name, MAX_SERVER, hash)
}

/// `a__b` as `a_b`, and `_a_` as `a`.
fn without_double(name: &str) -> String {
    let mut part = String::with_capacity(name.len());
    for c in name.chars() {
        if c != '_' || !part.ends_with('_') {
            part.push(c);
        }
    }
    part.trim_matches('_').to_owned()
}

/// A name that looks like one of ours with a hash gets one, too, or it could pass for it.
fn has_hash(part: &str) -> bool {
    let is_hash =
        |end: &str| [HASH, LONG_HASH].contains(&end.len()) && end.chars().all(|c| c.is_ascii_hexdigit());
    part.rsplit_once('_').is_some_and(|(_, end)| is_hash(end))
}

/// The part for each tool or prompt of one server, by the name the server gives it.
pub(crate) fn tool_parts<'a>(
    server: &str,
    names: impl IntoIterator<Item = &'a str>,
) -> BTreeMap<String, String> {
    let limit = MAX_NAME - full_name(server, "").len();
    let names: BTreeSet<&str> = names.into_iter().collect();
    let mut plain: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    for name in names {
        plain.entry(allowed(name)).or_default().push(name);
    }
    let mut parts = BTreeMap::new();
    for (part, names) in plain {
        for name in &names {
            let fits = !part.is_empty() && part.len() <= limit;
            let part = if fits && (names.len() == 1 || part == *name) {
                part.clone()
            } else {
                with_hash(&part, name, limit, HASH)
            };
            parts.insert((*name).to_owned(), part);
        }
    }
    parts
}

/// The servers that may run now, to tell how people write a tool of one of them, and whether that could be a tool
/// of another one.
#[derive(Default)]
pub(crate) struct Written(Vec<Space>);

struct Space {
    part: String,
    /// The name of a tool there, still without the tool.
    name: McpName,
    /// What the whole names of its tools begin with.
    starts: Vec<String>,
    offer: Arc<Offer>,
}

impl Space {
    fn new((part, entry, offer): (&str, &ServerEntry, Arc<Offer>)) -> Self {
        let name =
            McpName { of_plugin: entry.scope == Scope::Plugin, ..McpName::new(entry.name.as_str(), "") };
        Self { part: part.to_owned(), starts: name.all(), name, offer }
    }

    fn whole_names(&self, tool: &str) -> Vec<String> {
        McpName { tool: tool.to_owned(), ..self.name.clone() }.all()
    }

    /// Whether one of its tools can be written like a tool of the server whose names begin with `start`.
    fn has_one_in(&self, start: &str) -> bool {
        self.offer
            .tools
            .iter()
            .any(|tool| self.whole_names(&tool.original).iter().any(|whole| whole.starts_with(start)))
    }
}

impl Written {
    pub(crate) fn new<'a>(servers: impl IntoIterator<Item = (&'a str, &'a ServerEntry, Arc<Offer>)>) -> Self {
        Self(servers.into_iter().map(Space::new).collect())
    }

    /// The names of a tool, by the part of its server and what that server calls it.
    pub(crate) fn tool(&self, part: &str, tool: &str) -> McpName {
        let Some(own) = self.0.iter().find(|space| space.part == part) else {
            return McpName::new(part, tool);
        };
        let whole = own.whole_names(tool);
        let is_shared = self.0.iter().filter(|other| other.part != part).any(|other| {
            other.starts.iter().any(|theirs| {
                // The tools of `a__b` all begin like those of `a`. They are the same only when `a` has one that does.
                own.starts.iter().zip(&whole).any(|(ours, whole)| {
                    whole.starts_with(theirs) && (theirs.len() >= ours.len() || other.has_one_in(ours))
                })
            })
        });
        McpName { tool: tool.to_owned(), is_shared, before: self.before(own), ..own.name.clone() }
    }

    /// What the server was called until 0.1.5: without a double `_` or one at an end, and cut earlier. Not when that is
    /// the name of another one now.
    fn before(&self, own: &Space) -> Option<String> {
        let name = &own.name.server;
        let mut before = without_double(&allowed(name));
        if before.len() > MAX_BEFORE {
            before = with_hash(&before, name, MAX_BEFORE, HASH);
        }
        let start = format!("mcp__{before}__");
        let is_free = || !self.0.iter().any(|space| space.starts.contains(&start));
        (!before.is_empty() && is_free()).then_some(before)
    }
}

fn with_hash(part: &str, name: &str, limit: usize, letters: usize) -> String {
    let hash: String = Sha256::digest(name.as_bytes()).iter().map(|byte| format!("{byte:02x}")).collect();
    let kept: String = part.chars().take(limit - letters - 1).collect();
    format!("{}_{}", kept.trim_end_matches('_'), &hash[..letters])
}

fn allowed(name: &str) -> String {
    name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parts_of<'a>(names: impl IntoIterator<Item = &'a str>) -> BTreeMap<String, String> {
        server_parts(names.into_iter().map(|name| (name, Scope::User)))
    }

    /// A model calls the tools of a plugin as in Claude Code, so that what a skill of it says is right.
    #[test]
    fn the_server_of_a_plugin_has_the_name_of_claude_code() {
        let part = |name: &str, scope| server_parts([(name, scope)]).remove(name).unwrap();
        for (name, whole) in [
            ("greet:db", "plugin_greet_db"),
            ("playwright:playwright", "plugin_playwright_playwright"),
            ("my-plugin:database-tools", "plugin_my-plugin_database-tools"),
        ] {
            assert_eq!(part(name, Scope::Plugin), whole);
        }
        // Where one name ends isn't clear, it is too long, or it isn't plain.
        let others = ["a_b:c", "a:b_c", "a-plugin-with-a-name:and-its-server", "a:b.c", "a:b:c"];
        let cut: BTreeSet<String> = others.iter().map(|name| part(name, Scope::Plugin)).collect();
        assert!(cut.len() == others.len() && cut.iter().all(|part| has_hash(part)), "{cut:?}");
        // Nobody can give a server of their own the name of one.
        assert!(has_hash(&part("plugin_greet_db", Scope::User)));
        assert_eq!(part("github-enterprise-production", Scope::User), "github-enterprise-production");
    }

    /// CC-793
    #[test]
    fn other_characters_become_underscores() {
        let servers = parts_of(["my.server", "a__b", "_x_", "plain", "a-b_c"]);
        assert_eq!(servers["my.server"], "my_server_9661c5");
        assert!(servers["a__b"].starts_with("a_b_") && servers["_x_"].starts_with("x_"), "{servers:?}");
        assert_eq!((&*servers["plain"], &*servers["a-b_c"]), ("plain", "a-b_c"));
        assert_eq!(
            full_name("my_server", &tool_parts("my_server", ["do it"])["do it"]),
            "mcp__my_server__do_it"
        );
    }

    /// Nobody can add a server that changes the name of another one, or that gets a name which was allowed.
    #[test]
    fn the_name_of_a_server_depends_on_nothing_else() {
        let all = [
            "my.server",
            "my_server",
            "my server",
            "my_server_9661c5",
            "github-enterprise-production-eu-west",
            "github-enterprise-production",
            "plugin:server",
            "日本",
            "a__b",
            "a_b",
        ];
        let together = parts_of(all);
        for name in all {
            assert_eq!(parts_of([name])[name], together[name]);
        }
        assert_eq!(together.values().collect::<BTreeSet<_>>().len(), all.len(), "{together:?}");
        for part in together.values() {
            assert!(part.len() <= MAX_SERVER && !part.contains("__"), "{part}");
        }
        assert_ne!(together["my_server_9661c5"], "my_server_9661c5");
    }

    #[test]
    fn two_servers_with_one_hash_stay_two() {
        // Found by trying: both begin with the same six letters.
        let mut seen: BTreeMap<String, String> = BTreeMap::new();
        let (one, other) = (0..)
            .find_map(|n| {
                let name = format!("x.{n}");
                let hash = with_hash("x", &name, MAX_SERVER, HASH);
                seen.insert(hash, name.clone()).map(|before| (before, name))
            })
            .unwrap();
        let parts = parts_of([one.as_str(), other.as_str()]);
        assert_ne!(parts[&one], parts[&other]);
        assert!(parts.values().all(|part| part.len() <= MAX_SERVER));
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
        assert_ne!(parts_of(["a.b", "a_b"])["a.b"], "a_b");
    }
}
