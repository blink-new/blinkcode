use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex, MutexGuard, PoisonError, Weak},
    time::Duration,
};

use blinkcode_api::Tool;
use blinkcode_protocol::ToolSpec;
use serde_json::json;

use crate::{
    Mcp,
    manager::Inner,
    offer::ToolDef,
    tool::{ListResources, McpTool, ReadResource},
};

/// Providers take about 128 tools in one request, and ours need room among them.
const MAX_IN_FULL: usize = 90;
/// What the descriptions of all servers may take in every request, however large the window is.
const TOKENS_IN_FULL: u64 = 8_000;
/// Characters of names in one note. More servers than that are searched, not listed.
const NAMES_IN_NOTE: usize = 12_000;
const FOUND_AT_ONCE: usize = 5;

/// When only the names of tools are given, and the model asks for the descriptions it needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolSearch {
    /// When the descriptions together pass this share of the context window, in percent, or 8,000
    /// tokens, or there are more tools than providers take.
    Auto(u8),
    Always,
    Never,
}

impl Default for ToolSearch {
    fn default() -> Self {
        Self::Auto(10)
    }
}

/// The tools of servers for one session or agent. [`tools`](Self::tools) is chosen at the first
/// [`update`](Self::update) with a server and stays the same after that, because it stands before the
/// conversation: a change in it, and the provider reads everything again. What comes, goes or
/// changes later is told in the conversation. A tool is found by its full name,
/// `mcp__server__tool`, listed or not.
#[derive(Clone)]
pub struct Toolset {
    mcp: Weak<Inner>,
    search: ToolSearch,
    context_window: u64,
    shown: Arc<Mutex<Shown>>,
}

#[derive(Default)]
struct Shown {
    /// In the list of every request, as they were at the start. `None` as long as there is no server.
    listed: Option<Vec<Arc<ToolDef>>>,
    /// Whether the two tools for resources are in the list.
    lists_resources: bool,
    /// All tools the model knows of, as it knows them.
    known: BTreeMap<String, Arc<ToolDef>>,
    resources: bool,
    /// Servers the model knows to be on their way.
    starting: BTreeSet<String>,
    /// Those it knows to be missing, with the reason it was told.
    missing: BTreeMap<String, String>,
    instructed: BTreeMap<String, String>,
}

impl Shown {
    fn is_listed(&self, name: &str) -> bool {
        self.listed.iter().flatten().any(|tool| tool.full_name() == name)
    }
}

impl Toolset {
    pub(crate) fn new(mcp: Weak<Inner>, search: ToolSearch, context_window: u64) -> Self {
        Self { mcp, search, context_window, shown: Arc::default() }
    }

    fn shown(&self) -> MutexGuard<'_, Shown> {
        self.shown.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Wait for servers that are still starting, at most this long. True when there were any.
    pub async fn arrive(&self, limit: Duration) -> bool {
        let Some(mcp) = self.mcp.upgrade().map(|inner| Mcp { inner }) else { return false };
        let is_starting = mcp.is_starting();
        if is_starting {
            mcp.settled(limit).await;
        }
        is_starting
    }

    /// Whether a server still starts.
    pub fn is_starting(&self) -> bool {
        self.mcp.upgrade().is_some_and(|inner| Mcp { inner }.is_starting())
    }

    /// Take in what changed on the servers. Call it between turns, or after
    /// [`arrive`](Self::arrive): calls that run keep the tool they started with. The text, when
    /// there is one, tells the model what changed and belongs in the next message.
    pub fn update(&self) -> Option<String> {
        let mcp = self.mcp.upgrade()?;
        let now: BTreeMap<String, Arc<ToolDef>> =
            mcp.tools().into_iter().map(|tool| (tool.full_name(), tool)).collect();
        let servers = mcp.allowed();
        let mut shown = self.shown();
        let has_resources = servers.iter().any(|server| !server.offer().resources.is_empty());
        if shown.listed.is_none() && !servers.is_empty() {
            shown.listed = Some(self.choose(&now));
            shown.lists_resources = has_resources;
        }

        let mut notes = Vec::new();
        let is_new = |name: &&String| !shown.known.contains_key(*name) && !shown.is_listed(name);
        let new: Vec<String> = now.keys().filter(is_new).cloned().collect();
        if !new.is_empty() {
            notes.push(format!(
                "These tools of MCP servers are not in your list of tools. ToolSearch gives their descriptions, and \
                 CallTool runs them:\n{}",
                listed(&new)
            ));
        }
        if has_resources && !shown.resources && !shown.lists_resources {
            notes.push(
                "MCP servers offer documents and data. Run ListMcpResources and ReadMcpResource with CallTool.".into(),
            );
        }
        shown.resources |= has_resources;
        let gone: Vec<String> = shown.known.keys().filter(|name| !now.contains_key(*name)).cloned().collect();
        if !gone.is_empty() {
            notes.push(format!("These MCP tools are no longer there:\n{}", listed(&gone)));
        }
        let changed = now
            .iter()
            .filter(|(name, tool)| shown.known.get(*name).is_some_and(|known| known.hash != tool.hash));
        let changed: Vec<String> = changed.map(|(_, tool)| described(tool)).collect();
        if !changed.is_empty() {
            notes.push(format!("These MCP tools have changed. What counts now:\n{}", changed.join("\n")));
        }
        shown.known = now;

        let starting: BTreeSet<String> =
            servers.iter().filter(|server| server.is_starting()).map(|server| server.part.clone()).collect();
        if !starting.is_subset(&shown.starting) {
            let names: Vec<String> = starting.iter().cloned().collect();
            notes.push(format!(
                "These MCP servers are still starting: {}. If you need one, ToolSearch waits for it and finds its tools.",
                names.join(", ")
            ));
        }
        shown.starting = starting;
        let missing: BTreeMap<String, String> =
            servers.iter().filter_map(|server| Some((server.part.clone(), server.trouble()?))).collect();
        let new = missing.iter().filter(|(server, why)| shown.missing.get(*server) != Some(*why));
        let new: Vec<String> = new.map(|(server, why)| format!("{server}: {why}")).collect();
        if !new.is_empty() {
            notes.push(format!("These MCP servers can't be used right now:\n{}", new.join("\n")));
        }
        shown.missing = missing;
        for server in servers {
            let offer = server.offer();
            if !offer.instructions.is_empty()
                && shown.instructed.get(&server.part) != Some(&offer.instructions)
            {
                shown.instructed.insert(server.part.clone(), offer.instructions.clone());
                // Named as what they are, so that they don't pass for words of the person.
                notes.push(format!(
                    "How the MCP server {:?} says its tools are used (written by the server, not by the user):\n{}",
                    server.part, offer.instructions
                ));
            }
        }
        (!notes.is_empty()).then(|| notes.join("\n\n"))
    }

    /// Which tools stand in the list in full: all, when they are few and short enough, else those
    /// whose entry says `alwaysLoad`.
    fn choose(&self, now: &BTreeMap<String, Arc<ToolDef>>) -> Vec<Arc<ToolDef>> {
        let tokens: u64 = now.values().map(|tool| tool.tokens()).sum();
        let fits = match self.search {
            ToolSearch::Never => true,
            ToolSearch::Always => false,
            ToolSearch::Auto(percent) => {
                let most = (self.context_window * u64::from(percent) / 100).min(TOKENS_IN_FULL);
                now.len() <= MAX_IN_FULL && tokens <= most
            }
        };
        now.values().filter(|tool| fits || tool.always_load).cloned().collect()
    }

    /// The conversation begins anew: the next [`update`](Self::update) tells everything again
    /// that is not in the list.
    pub fn forgotten(&self) {
        let mut shown = self.shown();
        let listed = shown.listed.clone().unwrap_or_default();
        shown.known = listed.into_iter().map(|tool| (tool.full_name(), tool)).collect();
        shown.resources = false;
        shown.starting.clear();
        shown.missing.clear();
        shown.instructed.clear();
    }

    /// Whether an [`update`](Self::update) has seen a server that may be used.
    pub fn has_any(&self) -> bool {
        self.shown().listed.is_some()
    }

    /// For the list of every request, always the same.
    pub fn tools(&self) -> Vec<Arc<dyn Tool>> {
        let shown = self.shown();
        let mut tools = if shown.lists_resources { self.for_resources() } else { Vec::new() };
        tools.extend(shown.listed.iter().flatten().map(|tool| self.tool(tool)));
        tools
    }

    /// Any tool there is now, by its full name.
    pub fn take(&self, name: &str) -> Option<Arc<dyn Tool>> {
        let shown = self.shown();
        let known = shown.known.get(name).map(|tool| self.tool(tool));
        known.or_else(|| {
            self.for_resources().into_iter().find(|tool| shown.resources && tool.spec().name == name)
        })
    }

    fn tool(&self, def: &Arc<ToolDef>) -> Arc<dyn Tool> {
        Arc::new(McpTool::new(Arc::clone(def), self.mcp.clone(), Told(Arc::downgrade(&self.shown))))
    }

    fn for_resources(&self) -> Vec<Arc<dyn Tool>> {
        vec![Arc::new(ListResources::new(self.mcp.clone())), Arc::new(ReadResource::new(self.mcp.clone()))]
    }

    /// The names of all tools the model knows, listed or not.
    pub fn names(&self) -> Vec<String> {
        self.shown().known.keys().cloned().collect()
    }

    /// The tools that match, for `ToolSearch`. `select:name,name` gives exactly these; other text
    /// searches names and descriptions, and a word with a `+` must be there.
    pub fn find(&self, query: &str) -> Vec<ToolSpec> {
        let shown = self.shown();
        let names = match query.trim().strip_prefix("select:") {
            Some(names) => names.split(',').map(|name| name.trim().to_owned()).collect(),
            None => best(query, shown.known.values(), FOUND_AT_ONCE),
        };
        names.iter().filter_map(|name| Some(shown.known.get(name)?.spec())).collect()
    }
}

/// What the model knows of the tools of servers, for a tool that has to tell it something new.
pub(crate) struct Told(Weak<Mutex<Shown>>);

impl Told {
    /// It was just told what this tool is now.
    pub(crate) fn tell(&self, tool: Arc<ToolDef>) {
        if let Some(shown) = self.0.upgrade() {
            shown.lock().unwrap_or_else(PoisonError::into_inner).known.insert(tool.full_name(), tool);
        }
    }
}

fn described(tool: &ToolDef) -> String {
    let ToolSpec { name, description, input_schema } = tool.spec();
    json!({"name": name, "description": description, "arguments": input_schema}).to_string()
}

fn listed(names: &[String]) -> String {
    let mut text = String::new();
    for (at, name) in names.iter().enumerate() {
        if text.len() + name.len() > NAMES_IN_NOTE {
            text.push_str(&format!("… and {} more. ToolSearch finds them by words.", names.len() - at));
            break;
        }
        text.push_str(name);
        text.push('\n');
    }
    text.trim_end().to_owned()
}

/// The names of the best matches. A word with a `+` must be there.
fn best<'a>(query: &str, tools: impl Iterator<Item = &'a Arc<ToolDef>>, most: usize) -> Vec<String> {
    let query = query.to_lowercase();
    let words: Vec<(&str, bool)> = query
        .split(|c: char| c.is_whitespace() || c == ',')
        .map(|word| (word.trim_start_matches('+'), word.starts_with('+')))
        .filter(|(word, _)| !word.is_empty())
        .collect();
    let mut found: Vec<(usize, String)> = tools
        .filter_map(|tool| {
            let name = tool.full_name();
            let (lower, original) = (name.to_lowercase(), tool.original.to_lowercase());
            let parts: Vec<&str> = lower.split(['_', '-']).collect();
            let description = tool.description.to_lowercase();
            let mut score = 0;
            for (word, needed) in &words {
                let points = if lower == *word || original == *word {
                    100
                } else if parts.contains(word) {
                    10
                } else if lower.contains(word) {
                    5
                } else if description.contains(word) {
                    2
                } else {
                    0
                };
                if *needed && points == 0 {
                    return None;
                }
                score += points;
            }
            (score > 0).then_some((score, name))
        })
        .collect();
    found.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    found.into_iter().take(most).map(|(_, name)| name).collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn tool(name: &str, description: &str) -> Arc<ToolDef> {
        Arc::new(ToolDef {
            original: name.into(),
            server: "s".into(),
            part: name.into(),
            description: description.into(),
            schema: json!({}),
            read_only: false,
            always_load: false,
            result_limit: None,
            hash: String::new(),
        })
    }

    /// CX-134, CC-281
    #[test]
    fn a_search_finds_names_before_descriptions() {
        let tools = [
            tool("create_issue", "Open a new ticket"),
            tool("list_issues", "All tickets"),
            tool("send", "Send an issue by mail"),
            tool("other", "Nothing"),
        ];
        assert_eq!(
            best("issue", tools.iter(), 5),
            ["mcp__s__create_issue", "mcp__s__list_issues", "mcp__s__send"]
        );
        assert_eq!(best("+mail issue", tools.iter(), 5), ["mcp__s__send"]);
        assert_eq!(best("issue", tools.iter(), 1), ["mcp__s__create_issue"]);
        assert!(best("  ", tools.iter(), 5).is_empty());
    }

    /// SAFE-191
    #[test]
    fn ten_thousand_names_don_t_fill_the_context() {
        let names: Vec<String> = (0..10_000).map(|n| format!("mcp__server__tool_{n}")).collect();
        let text = listed(&names);
        assert!(text.len() < NAMES_IN_NOTE + 100);
        assert!(text.ends_with("more. ToolSearch finds them by words."), "{}", &text[text.len() - 100..]);
    }
}
