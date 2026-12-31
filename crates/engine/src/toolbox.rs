//! The tools of one agent. Some are sent with every request; the others are only named, and
//! come in when the model looks for them or simply calls them. A list of tools that nobody
//! uses would be paid for with every call.

use std::sync::{Arc, Mutex};

use blinkcode_api::Tool;
use blinkcode_protocol::ToolSpec;

use crate::{ToolSource, lock};

/// How many tools one search brings in.
const FOUND: usize = 5;

#[derive(Default)]
pub(crate) struct Toolbox {
    shelves: Mutex<Shelves>,
    servers: Option<Arc<dyn ToolSource>>,
    /// What this agent may have of the servers. `None` is everything.
    may_use: Option<MayUse>,
}

type MayUse = Box<dyn Fn(&str) -> bool + Send + Sync>;

#[derive(Default, Clone)]
struct Shelves {
    ready: Vec<Arc<dyn Tool>>,
    later: Vec<Arc<dyn Tool>>,
    /// The names in the order they were sent first. New ones go to the end, so what a provider
    /// has cached stays the same as far as possible.
    order: Vec<String>,
}

impl Toolbox {
    pub fn new(ready: Vec<Arc<dyn Tool>>, later: Vec<Arc<dyn Tool>>) -> Self {
        Self { shelves: Mutex::new(Shelves { ready, later, order: Vec::new() }), ..Self::default() }
    }

    pub fn with_servers(self, servers: Option<Arc<dyn ToolSource>>) -> Self {
        Self { servers, ..self }
    }

    /// The tools of an agent that gets those `may_use` lets through. Tools `at_once` names are
    /// ready from the start.
    pub fn part(
        &self,
        servers: Option<Arc<dyn ToolSource>>,
        may_use: impl Fn(&str) -> bool + Send + Sync + 'static,
        at_once: impl Fn(&str) -> bool,
    ) -> Self {
        let Shelves { ready, later, .. } = lock(&self.shelves).clone();
        let fits = |tool: &Arc<dyn Tool>| may_use(&tool.spec().name);
        let (now, later): (Vec<_>, Vec<_>) =
            later.into_iter().filter(fits).partition(|tool| at_once(&tool.spec().name));
        let own = Self::new(ready.into_iter().filter(fits).chain(now).collect(), later);
        Self { may_use: Some(Box::new(may_use)), ..own.with_servers(servers) }
    }

    /// For one who may change files and not make any.
    pub fn only_for_edits(self) -> Self {
        {
            let mut shelves = lock(&self.shelves);
            let Shelves { ready, later, .. } = &mut *shelves;
            for tool in ready.iter_mut().chain(later) {
                if let Some(narrow) = tool.only_for_edits() {
                    *tool = narrow;
                }
            }
        }
        self
    }

    /// The same tools in the same order, for one who goes on from a copy of the conversation.
    pub fn copy(&self) -> Self {
        Self {
            shelves: Mutex::new(lock(&self.shelves).clone()),
            servers: self.servers.clone(),
            may_use: None,
        }
    }

    /// These too, after the others.
    pub fn with(self, more: Vec<Arc<dyn Tool>>) -> Self {
        lock(&self.shelves).ready.extend(more);
        self
    }

    pub fn has(&self, name: &str) -> bool {
        let shelves = lock(&self.shelves);
        shelves.ready.iter().chain(&shelves.later).any(|tool| tool.spec().name == name)
    }

    /// Takes in what changed on the servers. Between turns only: a call that runs keeps the
    /// tool it started with. The text is for the model.
    pub fn update(&self) -> Option<String> {
        self.servers.as_ref().and_then(|servers| servers.update())
    }

    fn of_servers(&self) -> Vec<Arc<dyn Tool>> {
        let mut tools = self.servers.as_ref().map(|servers| servers.tools()).unwrap_or_default();
        if let Some(may_use) = &self.may_use {
            tools.retain(|tool| may_use(&tool.spec().name));
        }
        tools
    }

    /// What is sent with a request.
    pub fn specs(&self) -> Vec<ToolSpec> {
        let of_servers = self.of_servers();
        let mut shelves = lock(&self.shelves);
        let Shelves { ready, order, .. } = &mut *shelves;
        let find = |name: &str| ready.iter().chain(&of_servers).find(|tool| tool.spec().name == name);
        order.retain(|name| find(name).is_some());
        for tool in ready.iter().chain(&of_servers) {
            if !order.contains(&tool.spec().name) {
                order.push(tool.spec().name.clone());
            }
        }
        order.iter().filter_map(|name| Some(find(name)?.spec().clone())).collect()
    }

    /// The tool of a call. One that was only named is brought in: its own check of the
    /// arguments says what a call without its description got wrong.
    pub fn take(&self, name: &str) -> Result<Arc<dyn Tool>, String> {
        // Some models put wrappers around a name.
        let bare = name.split("<|").next().unwrap_or(name).trim();
        let bare = bare.strip_prefix("functions.").unwrap_or(bare);
        for wanted in [name, bare] {
            if let Some(tool) = self.take_exactly(wanted) {
                return Ok(tool);
            }
        }
        // One that could mean two tools means none.
        let mut names: Vec<String> = {
            let shelves = lock(&self.shelves);
            shelves.ready.iter().chain(&shelves.later).map(|tool| tool.spec().name.clone()).collect()
        };
        names.extend(self.of_servers().iter().map(|tool| tool.spec().name.clone()));
        let mut matching = names.iter().filter(|name| name.eq_ignore_ascii_case(bare));
        if let (Some(only), None) = (matching.next(), matching.next())
            && let Some(tool) = self.take_exactly(only)
        {
            return Ok(tool);
        }
        let shelves = lock(&self.shelves);
        let names: Vec<&str> = shelves.ready.iter().map(|tool| tool.spec().name.as_str()).collect();
        let what = if bare.is_empty() {
            "The call has no tool name.".into()
        } else {
            format!("There is no tool named {bare}.")
        };
        let has_more = !shelves.later.is_empty() || self.servers.is_some();
        let more = if has_more { " ToolSearch finds more." } else { "" };
        Err(format!("{what} The tools are: {}.{more}", names.join(", ")))
    }

    fn take_exactly(&self, name: &str) -> Option<Arc<dyn Tool>> {
        {
            let mut shelves = lock(&self.shelves);
            if let Some(tool) = shelves.ready.iter().find(|tool| tool.spec().name == name) {
                return Some(Arc::clone(tool));
            }
            if let Some(at) = shelves.later.iter().position(|tool| tool.spec().name == name) {
                return Some(shelves.bring(at));
            }
        }
        let servers = self.servers.as_ref()?;
        let there = || self.of_servers().into_iter().find(|tool| tool.spec().name == name);
        there().or_else(|| {
            servers.find(&format!("select:{name}"));
            there()
        })
    }

    /// Brings in what fits `query`: words, or `select:Name,Name`. Tools that are ready already
    /// are named too, so that nobody looks for them again.
    pub fn find(&self, query: &str) -> Vec<ToolSpec> {
        let mut found = self.find_own(query);
        if let Some(servers) = &self.servers {
            let allowed = |spec: &ToolSpec| self.may_use.as_ref().is_none_or(|may_use| may_use(&spec.name));
            found.extend(servers.find(query).into_iter().filter(allowed));
        }
        found
    }

    fn find_own(&self, query: &str) -> Vec<ToolSpec> {
        let mut shelves = lock(&self.shelves);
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

    /// Our own tools that are only named, for the model. Servers name theirs in
    /// [`update`](Self::update).
    pub fn describe_later(&self) -> Option<String> {
        let shelves = lock(&self.shelves);
        let names: Vec<&str> = shelves.later.iter().map(|tool| tool.spec().name.as_str()).collect();
        let list = names.join(", ");
        (!names.is_empty()).then(|| format!("More tools, loaded by ToolSearch or by calling them: {list}"))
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
            vec![tool("WebFetch", "Reads a web page."), tool("NotebookEdit", "Changes a Jupyter notebook.")],
        )
    }

    /// A server with one tool that is loaded and one that is only named.
    struct Server(Mutex<Vec<&'static str>>);

    impl ToolSource for Server {
        fn update(&self) -> Option<String> {
            None
        }
        fn tools(&self) -> Vec<Arc<dyn Tool>> {
            lock(&self.0).iter().map(|name| tool(name, "Of a server.")).collect()
        }
        fn find(&self, query: &str) -> Vec<ToolSpec> {
            if !query.contains("mcp__git__blame") {
                return Vec::new();
            }
            lock(&self.0).push("mcp__git__blame");
            vec![tool("mcp__git__blame", "Of a server.").spec().clone()]
        }
    }

    fn server() -> Arc<Server> {
        Arc::new(Server(Mutex::new(vec!["mcp__git__log"])))
    }

    fn names(specs: &[ToolSpec]) -> Vec<&str> {
        specs.iter().map(|spec| spec.name.as_str()).collect()
    }

    #[test]
    fn a_search_brings_tools_in_and_they_stay_at_the_end() {
        let tools = toolbox();
        assert_eq!(names(&tools.specs()), ["Read", "ToolSearch"]);
        assert_eq!(names(&tools.find("jupyter notebook")), ["NotebookEdit"]);
        assert_eq!(names(&tools.find("select:webfetch, Read, Nothing")), ["WebFetch", "Read"]);
        assert_eq!(names(&tools.specs()), ["Read", "ToolSearch", "NotebookEdit", "WebFetch"]);
        assert!(tools.find("quantum").is_empty() && tools.describe_later().is_none());
    }

    /// MODEL-134, MODEL-137
    #[test]
    fn a_call_finds_its_tool_also_when_it_was_only_named() {
        let tools = toolbox().with_servers(Some(server()));
        assert_eq!(tools.take("WebFetch").unwrap().spec().name, "WebFetch");
        assert_eq!(tools.take("functions.notebookedit<|x|>").unwrap().spec().name, "NotebookEdit");
        assert_eq!(tools.take("mcp__git__blame").unwrap().spec().name, "mcp__git__blame");
        assert_eq!(tools.take("MCP__git__log").unwrap().spec().name, "mcp__git__log");
        assert_eq!(tools.specs().len(), 6);
        let error = tools.take("Teleport").err().unwrap();
        assert!(
            error.contains("no tool named Teleport")
                && error.contains("Read")
                && error.contains("ToolSearch finds")
        );
    }

    /// What was sent once keeps its place, whatever comes and goes behind it.
    #[test]
    fn tools_of_servers_never_move_ours() {
        let server = server();
        let tools = toolbox().with_servers(Some(Arc::clone(&server) as Arc<dyn ToolSource>));
        assert_eq!(names(&tools.specs()), ["Read", "ToolSearch", "mcp__git__log"]);
        tools.find("select:WebFetch");
        assert_eq!(names(&tools.specs()), ["Read", "ToolSearch", "mcp__git__log", "WebFetch"]);
        lock(&server.0).clear();
        assert_eq!(names(&tools.specs()), ["Read", "ToolSearch", "WebFetch"]);
    }

    #[test]
    fn an_agent_gets_a_part() {
        let may_use = |name: &str| name != "Read" && name != "mcp__git__log";
        let part = toolbox().part(Some(server()), may_use, |name| name == "WebFetch");
        assert_eq!(names(&part.specs()), ["ToolSearch", "WebFetch"]);
        assert!(part.has("NotebookEdit") && !part.has("Read"));
        assert!(part.take("mcp__git__log").is_err() && part.take("mcp__git__blame").is_ok());
    }
}
