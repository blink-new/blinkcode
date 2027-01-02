//! The name of a tool of somebody else's server, as people write it: `mcp__server__tool`.
//!
//! A model calls the tool by a shorter name where that one is too long for providers, or could mean another
//! server. In a rule, a list of an agent and the matcher of a hook stands the whole name, as Claude Code
//! shows it, so each of them is compared here with every name the tool has.

use serde::{Deserialize, Serialize};

const START: &str = "mcp__";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpName {
    /// The server, as it is configured.
    pub server: String,
    /// The tool, as the server calls it.
    pub tool: String,
    /// A plugin brought the server, so Claude Code writes `plugin_` before it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub of_plugin: bool,
    /// What an earlier version of ours called the server. It stands in sessions that go on and in rules from then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<String>,
    /// A tool of another server can be written the same. What takes something away means both of them, and
    /// what gives something means neither.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_shared: bool,
    /// Its server says that a person has to agree to each call of it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub needs_person: bool,
}

/// Letters, digits, `_` and `-` stay. Every other sign is a `_` in a name.
fn sign(c: char) -> char {
    if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }
}

fn spelled(name: &str) -> String {
    name.chars().map(sign).collect()
}

/// The same for what somebody wrote, in which a star stands for any letters.
fn spelled_with_stars(text: &str) -> String {
    text.chars().map(|c| if "*?[]".contains(c) { c } else { sign(c) }).collect()
}

/// Whether a permission with this text can be for a tool of a server at all: it has to name the server
/// without a star.
pub fn names_a_server(text: &str) -> bool {
    let Some(rest) = text.trim().strip_prefix(START) else { return false };
    let literal = rest.split(['*', '?', '[']).next().unwrap_or_default();
    !literal.is_empty() && (literal == rest || literal.find("__").is_some_and(|at| at > 0))
}

impl McpName {
    pub fn new(server: impl Into<String>, tool: impl Into<String>) -> Self {
        Self {
            server: server.into(),
            tool: tool.into(),
            of_plugin: false,
            before: None,
            is_shared: false,
            needs_person: false,
        }
    }

    /// The best guess from the name for the model, where the server isn't at hand.
    pub fn of_call(called: &str) -> Option<Self> {
        short(called).map(|(server, tool)| Self::new(server, tool))
    }

    /// The server in the ways it is written, first the one of Claude Code. Until 0.1.5 the server of a plugin had only the
    /// second one here.
    pub fn servers(&self) -> Vec<String> {
        let name = spelled(&self.server);
        let of_plugin = self.of_plugin.then(|| format!("plugin_{name}"));
        of_plugin.into_iter().chain([name]).chain(self.before.clone()).collect()
    }

    /// The name Claude Code shows. It can be longer than a provider takes.
    pub fn whole(&self) -> String {
        self.all().swap_remove(0)
    }

    /// Every whole name it has.
    pub fn all(&self) -> Vec<String> {
        let tool = spelled(&self.tool);
        self.servers().iter().map(|server| format!("{START}{server}__{tool}")).collect()
    }

    /// Whether a text that takes something away, asks or only looks means this tool. One name that fits is
    /// enough. `called` is the name for the model, and `fits` compares a pattern with a name.
    pub fn is_meant(&self, called: &str, written: &str, fits: impl Fn(&str, &str) -> bool) -> bool {
        // In capitals or not: what takes something away was meant for this one.
        let written = spelled_with_stars(written).to_lowercase();
        let fits = |name: &str| fits(&written, &name.to_lowercase());
        // `mcp__reports` and `mcp__reports__v2` both stand for all tools of a server `reports__v2`.
        let is_whole_server = |server: &str| {
            let server = format!("{START}{server}").to_lowercase();
            server.strip_prefix(&written).is_some_and(|rest| rest.is_empty() || rest.starts_with("__"))
        };
        self.servers().iter().any(|server| is_whole_server(server))
            || short(called).is_some_and(|(server, _)| is_whole_server(server))
            || self.all().iter().any(|name| fits(name))
            || fits(called)
    }

    /// Whether a text that gives something means this tool, and can mean no other one.
    pub fn is_given(&self, called: &str, written: &str, fits: impl Fn(&str, &str) -> bool) -> bool {
        let written = spelled_with_stars(written);
        let (servers, tool) = (self.servers(), spelled(&self.tool));
        let gives = |server: &str, tool: &str| {
            let rest = written.strip_prefix(START).and_then(|rest| rest.strip_prefix(server));
            match rest {
                // Bare, `mcp__reports__v2` is the tool `v2` of a server `reports`.
                Some("") => !server.contains("__") && !server.ends_with('_'),
                Some(rest) => rest.strip_prefix("__").is_some_and(|rest| fits(rest, tool)),
                None => false,
            }
        };
        !self.is_shared && servers.iter().any(|server| gives(server, &tool))
            || short(called).is_some_and(|(server, tool)| {
                (!self.is_shared || self.is_only_of(server)) && gives(server, tool)
            })
    }

    /// Whether this short name of the server is no way to write another one.
    fn is_only_of(&self, short: &str) -> bool {
        !self.servers().iter().any(|server| server == short)
    }

    /// Whether a rule is about this server, or about one of its tools, as far as anybody can tell without them.
    pub fn is_server_of(&self, written: &str) -> bool {
        let written = spelled_with_stars(written).to_lowercase();
        self.servers().iter().any(|server| {
            let server = format!("{START}{server}").to_lowercase();
            let rest = written.strip_prefix(&server);
            rest.is_some_and(|rest| rest.is_empty() || rest.starts_with("__"))
                || server.strip_prefix(&written).is_some_and(|rest| rest.starts_with("__"))
        })
    }

    /// The permission for exactly this tool. None when each way to write it could mean another one, too, or when no
    /// permission counts for it.
    pub fn rule(&self, called: &str) -> Option<String> {
        if self.needs_person {
            return None;
        }
        if !self.is_shared {
            return Some(self.whole());
        }
        short(called).filter(|(server, _)| self.is_only_of(server)).map(|_| called.to_owned())
    }
}

/// The server and the tool in the name for a model. There `__` is never in the name of a server.
fn short(called: &str) -> Option<(&str, &str)> {
    called.strip_prefix(START)?.split_once("__")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A star at the end is all these tests need.
    fn fits(pattern: &str, name: &str) -> bool {
        pattern.strip_suffix('*').map_or(pattern == name, |start| name.starts_with(start))
    }

    fn name(server: &str, tool: &str) -> McpName {
        McpName::new(server, tool)
    }

    /// The examples of https://code.claude.com/docs/en/permissions.md#mcp, and names that were cut.
    #[test]
    fn what_is_written_means_the_tool() {
        let plugin = McpName { of_plugin: true, ..name("my-plugin:database-tools", "ask") };
        let long = "delete_everything_in_every_folder_of_every_project_of_this_company_now";
        for (tool, called, written, meant, given) in [
            (name("puppeteer", "navigate"), "mcp__puppeteer__navigate", "mcp__puppeteer", true, true),
            (name("puppeteer", "navigate"), "mcp__puppeteer__navigate", "mcp__puppeteer__*", true, true),
            (
                name("puppeteer", "navigate"),
                "mcp__puppeteer__navigate",
                "mcp__puppeteer__navigate",
                true,
                true,
            ),
            (name("puppeteer", "navigate"), "mcp__puppeteer__navigate", "mcp__puppet", false, false),
            (name("puppeteer", "navigate"), "mcp__puppeteer__navigate", "mcp__puppet*", true, false),
            (name("puppeteer", "navigate"), "mcp__puppeteer__navigate", "mcp__*", true, false),
            (name("my.server", "ask"), "mcp__my_server_9661c5__ask", "mcp__my_server__*", true, true),
            (name("my.server", "ask"), "mcp__my_server_9661c5__ask", "mcp__my.server", true, true),
            (name("my.server", "ask"), "mcp__my_server_9661c5__ask", "mcp__my_server_9661c5", true, true),
            (name("reports__v2", "ask"), "mcp__reports_v2_1a2b3c__ask", "mcp__reports__v2__*", true, true),
            (name("reports__v2", "ask"), "mcp__reports_v2_1a2b3c__ask", "mcp__reports__v2", true, false),
            (name("reports__v2", "ask"), "mcp__reports_v2_1a2b3c__ask", "mcp__reports", true, false),
            (name("reports_", "ask"), "mcp__reports_1a2b3c__ask", "mcp__reports_", true, false),
            (name("reports_", "ask"), "mcp__reports_1a2b3c__ask", "mcp__reports___*", true, true),
            (name("reports", "v2__ask"), "mcp__reports__v2__ask", "mcp__reports__v2", false, false),
            (
                plugin.clone(),
                "mcp__my-plugin_1a2b3c__ask",
                "mcp__plugin_my-plugin_database-tools__*",
                true,
                true,
            ),
            (
                plugin.clone(),
                "mcp__my-plugin_1a2b3c__ask",
                "mcp__plugin_my-plugin_database-tools",
                true,
                true,
            ),
            (plugin, "mcp__my-plugin_1a2b3c__ask", "mcp__my-plugin_database-tools__ask", true, true),
            (name("s", long), "mcp__s__delete_1a2b3c", &format!("mcp__s__{long}"), true, true),
            (name("s", long), "mcp__s__delete_1a2b3c", "mcp__s__delete_everything_*", true, true),
            (
                name("puppeteer", "navigate"),
                "mcp__puppeteer__navigate",
                "mcp__Puppeteer__NAVIGATE",
                true,
                false,
            ),
            (name("puppeteer", "navigate"), "mcp__puppeteer__navigate", "mcp__Puppeteer", true, false),
        ] {
            let found = (tool.is_meant(called, written, fits), tool.is_given(called, written, fits));
            assert_eq!(found, (meant, given), "{written} for {tool:?}");
        }
    }

    #[test]
    fn what_could_be_two_tools_is_taken_from_both_and_given_to_neither() {
        let dot = McpName { is_shared: true, ..name("my.server", "ask") };
        let plain = McpName { is_shared: true, ..name("my_server", "ask") };
        let (of_dot, of_plain) = ("mcp__my_server_9661c5__ask", "mcp__my_server__ask");
        for written in ["mcp__my_server", "mcp__my_server__*", "mcp__my_server__ask"] {
            assert!(
                dot.is_meant(of_dot, written, fits) && plain.is_meant(of_plain, written, fits),
                "{written}"
            );
            assert!(
                !dot.is_given(of_dot, written, fits) && !plain.is_given(of_plain, written, fits),
                "{written}"
            );
        }
        assert!(dot.is_given(of_dot, "mcp__my_server_9661c5", fits));
        assert!(!plain.is_given(of_plain, "mcp__my_server_9661c5", fits));
        assert_eq!(dot.rule(of_dot).as_deref(), Some(of_dot));
        assert_eq!(plain.rule(of_plain), None);
    }

    #[test]
    fn a_permission_names_its_server() {
        for written in ["mcp__a", "mcp__a__*", "mcp__a__get_*", "mcp__a__b__*", "mcp__my.server"] {
            assert!(names_a_server(written), "{written}");
        }
        for written in ["mcp__*", "mcp__a*", "mcp__*__get", "mcp__?a__b", "mcp____*", "mcp__", "*", "Bash"] {
            assert!(!names_a_server(written), "{written}");
        }
    }

    /// What older versions wrote into the file of a session.
    #[test]
    fn a_call_of_an_older_session_is_read() {
        let old: McpName = serde_json::from_str(r#"{"server":"a","tool":"b"}"#).unwrap();
        assert_eq!(old, name("a", "b"));
        assert_eq!(serde_json::to_string(&old).unwrap(), r#"{"server":"a","tool":"b"}"#);
    }
}
