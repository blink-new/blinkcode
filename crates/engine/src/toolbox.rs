//! The tools of one agent. Some are sent with every request; the others are only named, and
//! come in when the model looks for them or simply calls them. A list of tools that nobody
//! uses would be paid for with every call.

use std::sync::{Arc, Mutex};

use blinkcode_api::Tool;
use blinkcode_protocol::ToolSpec;

use crate::lock;

/// How many tools one search brings in.
const FOUND: usize = 5;
/// Names of one server that are listed. A search finds the others.
const LISTED: usize = 30;

#[derive(Default)]
pub(crate) struct Toolbox(Mutex<Shelves>);

#[derive(Default, Clone)]
struct Shelves {
    /// In the order they are sent. New ones go to the end, so what a provider has cached stays
    /// the same as far as possible.
    ready: Vec<Arc<dyn Tool>>,
    later: Vec<Arc<dyn Tool>>,
}

impl Toolbox {
    pub fn new(ready: Vec<Arc<dyn Tool>>, later: Vec<Arc<dyn Tool>>) -> Self {
        Self(Mutex::new(Shelves { ready, later }))
    }

    /// The tools of an agent that gets those `may_use` lets through. Tools `at_once` names are
    /// ready from the start.
    pub fn part(&self, may_use: impl Fn(&str) -> bool, at_once: impl Fn(&str) -> bool) -> Self {
        let Shelves { ready, later } = lock(&self.0).clone();
        let fits = |tool: &Arc<dyn Tool>| may_use(&tool.spec().name);
        let (now, later): (Vec<_>, Vec<_>) =
            later.into_iter().filter(fits).partition(|tool| at_once(&tool.spec().name));
        Self::new(ready.into_iter().filter(fits).chain(now).collect(), later)
    }

    /// These too, after the others.
    pub fn with(self, more: Vec<Arc<dyn Tool>>) -> Self {
        lock(&self.0).ready.extend(more);
        self
    }

    pub fn has(&self, name: &str) -> bool {
        let shelves = lock(&self.0);
        shelves.ready.iter().chain(&shelves.later).any(|tool| tool.spec().name == name)
    }

    pub fn count(&self) -> usize {
        lock(&self.0).ready.len()
    }

    pub fn specs(&self) -> Vec<ToolSpec> {
        lock(&self.0).ready.iter().map(|tool| tool.spec().clone()).collect()
    }

    /// The tool of a call. One that was only named is brought in: its own check of the
    /// arguments says what a call without its description got wrong.
    pub fn take(&self, name: &str) -> Result<Arc<dyn Tool>, String> {
        let mut shelves = lock(&self.0);
        if let Some(tool) = shelves.ready.iter().find(|tool| tool.spec().name == name) {
            return Ok(Arc::clone(tool));
        }
        if let Some(at) = shelves.later.iter().position(|tool| tool.spec().name == name) {
            return Ok(shelves.bring(at));
        }
        // Some models put wrappers around a name. One that could mean two tools means none.
        let bare = name.split("<|").next().unwrap_or(name).trim();
        let bare = bare.strip_prefix("functions.").unwrap_or(bare);
        let same = |tool: &Arc<dyn Tool>| tool.spec().name.eq_ignore_ascii_case(bare);
        let matching: Vec<Arc<dyn Tool>> =
            shelves.ready.iter().chain(&shelves.later).filter(|tool| same(tool)).cloned().collect();
        if let [tool] = matching.as_slice() {
            if let Some(at) = shelves.later.iter().position(same) {
                shelves.bring(at);
            }
            return Ok(Arc::clone(tool));
        }
        let names: Vec<&str> = shelves.ready.iter().map(|tool| tool.spec().name.as_str()).collect();
        let what = if bare.is_empty() {
            "The call has no tool name.".into()
        } else {
            format!("There is no tool named {bare}.")
        };
        let more = if shelves.later.is_empty() { "" } else { " ToolSearch finds more." };
        Err(format!("{what} The tools are: {}.{more}", names.join(", ")))
    }

    /// Brings in what fits `query`: words, or `select:Name,Name`. Tools that are ready already
    /// are named too, so that nobody looks for them again.
    pub fn find(&self, query: &str) -> Vec<ToolSpec> {
        let mut shelves = lock(&self.0);
        let wanted: Vec<String> = match query.trim().strip_prefix("select:") {
            Some(names) => names.split(',').map(|name| name.trim().to_lowercase()).collect(),
            None => {
                let words: Vec<String> = words_of(query);
                let mut fitting: Vec<(usize, String)> = shelves
                    .later
                    .iter()
                    .chain(&shelves.ready)
                    .map(|tool| (score(tool.spec(), &words), tool.spec().name.to_lowercase()))
                    .filter(|(score, _)| *score > 0)
                    .collect();
                fitting.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
                fitting.into_iter().take(FOUND).map(|(_, name)| name).collect()
            }
        };
        let mut found = Vec::new();
        for name in wanted {
            let is_it = |tool: &Arc<dyn Tool>| tool.spec().name.to_lowercase() == name;
            if let Some(tool) = shelves.ready.iter().find(|tool| is_it(tool)) {
                found.push(tool.spec().clone());
            } else if let Some(at) = shelves.later.iter().position(is_it) {
                found.push(shelves.bring(at).spec().clone());
            }
        }
        found
    }

    /// The tools that are only named, for the model. `None` when there are none.
    pub fn describe_later(&self) -> Option<String> {
        let shelves = lock(&self.0);
        if shelves.later.is_empty() {
            return None;
        }
        let mut own = Vec::new();
        let mut servers: Vec<(String, Vec<String>)> = Vec::new();
        for tool in &shelves.later {
            let name = &tool.spec().name;
            match name.strip_prefix("mcp__").and_then(|rest| rest.split_once("__")) {
                None => own.push(name.clone()),
                Some((server, name)) => match servers.iter_mut().find(|(known, _)| known == server) {
                    Some((_, names)) => names.push(name.into()),
                    None => servers.push((server.into(), vec![name.into()])),
                },
            }
        }
        let mut text = String::from("More tools, loaded by ToolSearch or by calling them:");
        if !own.is_empty() {
            text.push_str(&format!(" {}", own.join(", ")));
        }
        for (server, names) in servers {
            let more = names.len().saturating_sub(LISTED);
            let more = if more > 0 { format!(" and {more} more") } else { String::new() };
            let listed = names[..names.len().min(LISTED)].join(", ");
            text.push_str(&format!("\n- mcp__{server}__*: {listed}{more}"));
        }
        Some(text)
    }
}

impl Shelves {
    fn bring(&mut self, at: usize) -> Arc<dyn Tool> {
        let tool = self.later.remove(at);
        self.ready.push(Arc::clone(&tool));
        tool
    }
}

fn words_of(text: &str) -> Vec<String> {
    let lower = text.to_lowercase();
    lower.split(|c: char| !c.is_alphanumeric()).filter(|word| word.len() > 1).map(str::to_owned).collect()
}

/// A word in the name says more than one in the description.
fn score(spec: &ToolSpec, words: &[String]) -> usize {
    let (name, about) = (spec.name.to_lowercase(), spec.description.to_lowercase());
    words.iter().map(|word| 4 * usize::from(name.contains(word)) + usize::from(about.contains(word))).sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use blinkcode_api::{ToolContext, ToolError, ToolOutput};
    use blinkcode_protocol::Access;
    use serde_json::{Value, json};

    struct Named(ToolSpec);

    #[async_trait::async_trait]
    impl Tool for Named {
        fn spec(&self) -> &ToolSpec {
            &self.0
        }
        fn access(&self, _: &Value, _: &ToolContext) -> Result<Access, ToolError> {
            Ok(Access::None)
        }
        fn title(&self, _: &Value) -> String {
            String::new()
        }
        async fn run(&self, _: Value, _: ToolContext) -> Result<ToolOutput, ToolError> {
            Ok(ToolOutput::default())
        }
    }

    fn tool(name: &str, description: &str) -> Arc<dyn Tool> {
        Arc::new(Named(ToolSpec {
            name: name.into(),
            description: description.into(),
            input_schema: json!({}),
        }))
    }

    fn toolbox() -> Toolbox {
        Toolbox::new(
            vec![tool("Read", "Reads a file."), tool("ToolSearch", "Finds tools.")],
            vec![
                tool("WebFetch", "Reads a web page."),
                tool("NotebookEdit", "Changes a Jupyter notebook."),
                tool("mcp__github__create_issue", "Opens an issue."),
                tool("mcp__github__list_issues", "Lists issues."),
            ],
        )
    }

    fn names(specs: &[ToolSpec]) -> Vec<&str> {
        specs.iter().map(|spec| spec.name.as_str()).collect()
    }

    #[test]
    fn a_search_brings_tools_in_and_they_stay_at_the_end() {
        let tools = toolbox();
        assert_eq!(names(&tools.find("jupyter notebook")), ["NotebookEdit"]);
        assert_eq!(names(&tools.find("select:webfetch, Read, Nothing")), ["WebFetch", "Read"]);
        assert_eq!(names(&tools.specs()), ["Read", "ToolSearch", "NotebookEdit", "WebFetch"]);
        assert_eq!(tools.find("github issue").len(), 2);
        assert!(tools.find("quantum").is_empty() && tools.describe_later().is_none());
    }

    /// MODEL-134, MODEL-137
    #[test]
    fn a_call_finds_its_tool_also_when_it_was_only_named() {
        let tools = toolbox();
        assert_eq!(tools.take("WebFetch").unwrap().spec().name, "WebFetch");
        assert_eq!(tools.count(), 3);
        assert_eq!(tools.take("functions.notebookedit<|x|>").unwrap().spec().name, "NotebookEdit");
        assert_eq!(tools.count(), 4);
        let error = tools.take("Teleport").err().unwrap();
        assert!(
            error.contains("no tool named Teleport")
                && error.contains("Read")
                && error.contains("ToolSearch finds")
        );
    }

    #[test]
    fn what_is_only_named_takes_little_room() {
        let text = toolbox().describe_later().unwrap();
        assert!(
            text.contains(": WebFetch, NotebookEdit\n- mcp__github__*: create_issue, list_issues"),
            "{text}"
        );
        let many = (0..200).map(|n| tool(&format!("mcp__big__tool_{n}"), "x")).collect();
        assert!(Toolbox::new(Vec::new(), many).describe_later().unwrap().ends_with("tool_29 and 170 more"));
    }

    #[test]
    fn an_agent_gets_a_part() {
        let part = toolbox().part(|name| name != "Read", |name| name == "WebFetch");
        assert_eq!(names(&part.specs()), ["ToolSearch", "WebFetch"]);
        assert!(part.has("NotebookEdit") && !part.has("Read"));
    }
}
