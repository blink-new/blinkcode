use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, MutexGuard, PoisonError, Weak},
};

use blinkcode_api::Tool;
use blinkcode_protocol::ToolSpec;

use crate::{
    manager::Inner,
    offer::ToolDef,
    tool::{ListResources, McpTool, ReadResource},
};

/// Providers take about 128 tools in one request, and ours need room among them.
const MAX_IN_FULL: usize = 90;
/// Characters of names in one note. More servers than that are searched, not listed.
const NAMES_IN_NOTE: usize = 12_000;
const FOUND_AT_ONCE: usize = 5;

/// When only the names of tools are given, and the model loads the ones it needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolSearch {
    /// When the descriptions together pass this share of the context window, in percent, or
    /// there are more tools than providers take.
    Auto(u8),
    Always,
    Never,
}

impl Default for ToolSearch {
    fn default() -> Self {
        Self::Auto(10)
    }
}

/// The MCP tools one session or agent gives its model.
///
/// The list only grows at its end while nothing is switched off, so the part of a request a
/// provider has cached stays the same. A tool is found by its full name, `mcp__server__tool`.
#[derive(Clone)]
pub struct Toolset {
    mcp: Weak<Inner>,
    search: ToolSearch,
    context_window: u64,
    shown: Arc<Mutex<Shown>>,
}

#[derive(Default)]
struct Shown {
    /// Given to the model in full, in the order in which it got them.
    loaded: Vec<Arc<ToolDef>>,
    /// Known to the model by name only.
    hidden: BTreeMap<String, Arc<ToolDef>>,
    /// Once on it stays on: going back would change the start of every request.
    searching: bool,
    resources: bool,
    instructed: BTreeMap<String, String>,
}

impl Toolset {
    pub(crate) fn new(mcp: Weak<Inner>, search: ToolSearch, context_window: u64) -> Self {
        Self { mcp, search, context_window, shown: Arc::default() }
    }

    fn shown(&self) -> MutexGuard<'_, Shown> {
        self.shown.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Take in what changed on the servers. Call it between turns, never inside one: calls that
    /// run keep the tool they started with. The text, when there is one, tells the model what
    /// changed and belongs in the next message.
    pub fn update(&self) -> Option<String> {
        let mcp = self.mcp.upgrade()?;
        let now: BTreeMap<String, Arc<ToolDef>> =
            mcp.tools().into_iter().map(|tool| (tool.full_name(), tool)).collect();
        let mut shown = self.shown();
        let mut notes = Vec::new();

        let mut gone = Vec::new();
        shown.loaded.retain_mut(|tool| match now.get(&tool.full_name()) {
            Some(tool_now) => {
                *tool = Arc::clone(tool_now);
                true
            }
            None => {
                gone.push(tool.full_name());
                false
            }
        });
        gone.extend(shown.hidden.keys().filter(|name| !now.contains_key(*name)).cloned());

        let loaded: Vec<String> = shown.loaded.iter().map(|tool| tool.full_name()).collect();
        let waiting: Vec<(&String, &Arc<ToolDef>)> =
            now.iter().filter(|(name, _)| !loaded.contains(name)).collect();
        shown.searching |= match self.search {
            ToolSearch::Never => false,
            ToolSearch::Always => !now.is_empty(),
            ToolSearch::Auto(percent) => {
                let tokens: u64 = now.values().map(|tool| tool.tokens()).sum();
                now.len() > MAX_IN_FULL || tokens > self.context_window * u64::from(percent) / 100
            }
        };
        let searching = shown.searching;
        let mut hidden = BTreeMap::new();
        let mut new_names = Vec::new();
        for (name, tool) in waiting {
            if !searching || tool.always_load {
                shown.loaded.push(Arc::clone(tool));
            } else {
                if !shown.hidden.contains_key(name) {
                    new_names.push(name.clone());
                }
                hidden.insert(name.clone(), Arc::clone(tool));
            }
        }
        shown.hidden = hidden;

        if !new_names.is_empty() {
            notes.push(format!(
                "These tools of MCP servers are there but not loaded. Load the ones you need with ToolSearch \
                 before you call them:\n{}",
                listed(&new_names)
            ));
        }
        if !gone.is_empty() {
            notes.push(format!("These MCP tools are no longer there:\n{}", listed(&gone)));
        }
        for server in mcp.allowed() {
            let offer = server.offer();
            shown.resources |= !offer.resources.is_empty();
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

    /// For the next request, in a fixed order. Includes `ListMcpResources` and `ReadMcpResource`
    /// when a server has resources.
    pub fn tools(&self) -> Vec<Arc<dyn Tool>> {
        let shown = self.shown();
        let mut tools: Vec<Arc<dyn Tool>> = Vec::new();
        if shown.resources {
            tools.push(Arc::new(ListResources::new(self.mcp.clone())));
            tools.push(Arc::new(ReadResource::new(self.mcp.clone())));
        }
        for tool in &shown.loaded {
            tools.push(Arc::new(McpTool::new(Arc::clone(tool), self.mcp.clone())));
        }
        tools
    }

    /// Whether some tools are known to the model by name only, so that it needs `ToolSearch`.
    pub fn is_searching(&self) -> bool {
        self.shown().searching
    }

    /// Load the tools that match, for `ToolSearch`. They are in [`tools`](Self::tools) from the
    /// next request on. `select:name,name` loads exactly these; other text searches names and
    /// descriptions, and a word with a `+` must be there.
    pub fn find(&self, query: &str) -> Vec<ToolSpec> {
        let mut shown = self.shown();
        let names = match query.trim().strip_prefix("select:") {
            Some(names) => names.split(',').map(|name| name.trim().to_owned()).collect(),
            None => best(query, shown.hidden.values(), FOUND_AT_ONCE),
        };
        let mut found = Vec::new();
        for name in names {
            if let Some(tool) = shown.hidden.remove(&name) {
                shown.loaded.push(tool);
            }
            found.extend(shown.loaded.iter().find(|tool| tool.full_name() == name).map(|tool| tool.spec()));
        }
        found
    }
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
