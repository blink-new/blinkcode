use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, MutexGuard, PoisonError, Weak},
};

use blinkcode_api::{Tool, ToolContext, ToolError, ToolOutput};
use blinkcode_protocol::{Access, ToolSpec};
use serde_json::{Value, json};

use crate::{
    manager::Inner,
    offer::ToolDef,
    schema::check_arguments,
    text::one_line,
    tool::{ListResources, McpTool, ReadResource},
};

/// Providers take about 128 tools in one request, and ours need room among them.
const MAX_IN_FULL: usize = 90;
/// Characters of names in one note. More servers than that are searched, not listed.
const NAMES_IN_NOTE: usize = 12_000;
const FOUND_AT_ONCE: usize = 5;
const FOUND_AT_MOST: usize = 20;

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

    /// For the next request, in a fixed order. Includes `ToolSearch` when tools are hidden, and
    /// `ListMcpResources` and `ReadMcpResource` when a server has resources.
    pub fn tools(&self) -> Vec<Arc<dyn Tool>> {
        let shown = self.shown();
        let mut tools: Vec<Arc<dyn Tool>> = Vec::new();
        if shown.searching {
            tools.push(Arc::new(Search::new(self.clone())));
        }
        if shown.resources {
            tools.push(Arc::new(ListResources::new(self.mcp.clone())));
            tools.push(Arc::new(ReadResource::new(self.mcp.clone())));
        }
        for tool in &shown.loaded {
            tools.push(Arc::new(McpTool::new(Arc::clone(tool), self.mcp.clone())));
        }
        tools
    }

    /// Load the tools that match and say what they are.
    fn load(&self, query: &str, most: usize) -> String {
        let mut shown = self.shown();
        let (names, missing) = match query.trim().strip_prefix("select:") {
            Some(names) => {
                let names =
                    names.split(',').map(str::trim).filter(|name| !name.is_empty()).map(str::to_owned);
                names.partition::<Vec<_>, _>(|name| {
                    shown.hidden.contains_key(name)
                        || shown.loaded.iter().any(|tool| tool.full_name() == *name)
                })
            }
            None => (best(query, shown.hidden.values(), most), Vec::new()),
        };
        let mut lines = Vec::new();
        for name in names {
            match shown.hidden.remove(&name) {
                Some(tool) => {
                    lines.push(format!("{name}: {}", one_line(&tool.description, 300)));
                    shown.loaded.push(tool);
                }
                None => lines.push(format!("{name}: is loaded already")),
            }
        }
        let mut text = if lines.is_empty() {
            format!(
                "No tool matches {query:?}. {} are not loaded; try other words, or a server's name.",
                shown.hidden.len()
            )
        } else {
            format!("Loaded. You can call them from your next step on:\n{}", lines.join("\n"))
        };
        if !missing.is_empty() {
            text.push_str(&format!("\nThere is no {}.", missing.join(", ")));
        }
        text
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

struct Search {
    spec: ToolSpec,
    tools: Toolset,
}

impl Search {
    fn new(tools: Toolset) -> Self {
        // Never changes: names are told in messages, so that the request stays cached.
        let spec = ToolSpec {
            name: "ToolSearch".into(),
            description: "Load tools of MCP servers that you know only by name. `select:name1,name2` loads \
                          exactly these. Other text searches names and descriptions and loads the best matches; \
                          put `+` before a word that must be there. A loaded tool can be called from the next step on."
                .into(),
            input_schema: json!({"type": "object", "required": ["query"], "properties": {
                "query": {"type": "string", "description": "`select:` with names, or words to search for"},
                "max_results": {"type": "integer", "description": "How many to load at most (default 5, up to 20)"}
            }}),
        };
        Self { spec, tools }
    }
}

#[async_trait::async_trait]
impl Tool for Search {
    fn spec(&self) -> &ToolSpec {
        &self.spec
    }

    fn access(&self, input: &Value, _context: &ToolContext) -> Result<Access, ToolError> {
        check_arguments(&self.spec.input_schema, input).map_err(ToolError::Failed)?;
        Ok(Access::None)
    }

    fn title(&self, input: &Value) -> String {
        one_line(input.get("query").and_then(Value::as_str).unwrap_or_default(), 120)
    }

    async fn run(&self, input: Value, _context: ToolContext) -> Result<ToolOutput, ToolError> {
        let query = input.get("query").and_then(Value::as_str).unwrap_or_default();
        let most =
            input.get("max_results").and_then(Value::as_u64).and_then(|most| usize::try_from(most).ok());
        Ok(ToolOutput::text(self.tools.load(query, most.unwrap_or(FOUND_AT_ONCE).clamp(1, FOUND_AT_MOST))))
    }
}

#[cfg(test)]
mod tests {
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
