//! The tools of one agent. The list of them stands before the conversation in every request, so it is
//! the same from the first request to the last. What servers bring later, or in large numbers, is
//! told in the conversation and runs through `CallTool`.

use std::sync::Arc;

use blinkcode_api::Tool;
use blinkcode_protocol::ToolSpec;

use crate::{
    MayUse, ToolSource,
    crew::{SEARCH, defang},
    envelope::CALL_TOOL,
};

/// The way to tools of servers that are not in the list.
const WAY: [&str; 2] = [SEARCH, CALL_TOOL];
/// How many names are proposed for one that doesn't exist.
const NEAR: usize = 3;

#[derive(Default)]
pub(crate) struct Toolbox {
    own: Vec<Arc<dyn Tool>>,
    servers: Option<Arc<dyn ToolSource>>,
    /// What this agent may have of the servers. `None` is everything.
    may_use: Option<MayUse>,
}

impl Toolbox {
    pub fn new(own: Vec<Arc<dyn Tool>>) -> Self {
        Self { own, ..Self::default() }
    }

    pub fn with_servers(self, servers: Option<Arc<dyn ToolSource>>) -> Self {
        Self { servers, ..self }
    }

    /// The tools of an agent that gets those `may_use` lets through.
    pub fn part(&self, servers: Option<Arc<dyn ToolSource>>, may_use: MayUse) -> Self {
        let own = self.own.iter().filter(|tool| may_use(&tool.spec().name, None)).cloned().collect();
        // Who has no way to them hears nothing of them.
        let servers = servers.filter(|_| may_use(CALL_TOOL, None));
        Self { own, servers, may_use: Some(may_use) }
    }

    /// For one who may change files and not make any.
    pub fn only_for_edits(self) -> Self {
        let narrow = |tool: Arc<dyn Tool>| tool.only_for_edits().unwrap_or(tool);
        Self { own: self.own.into_iter().map(narrow).collect(), ..self }
    }

    /// The same tools in the same order, for one who goes on from a copy of the conversation.
    pub fn copy(&self) -> Self {
        Self { own: self.own.clone(), servers: self.servers.clone(), may_use: self.may_use.clone() }
    }

    /// These too, after the others.
    pub fn with(mut self, more: Vec<Arc<dyn Tool>>) -> Self {
        self.own.extend(more);
        self
    }

    pub fn has(&self, name: &str) -> bool {
        self.own.iter().any(|tool| tool.spec().name == name)
    }

    /// Takes in what changed on the servers. Between turns only: a call that runs keeps the
    /// tool it started with. The text is for the model.
    pub fn update(&self) -> Option<String> {
        // Servers wrote a part of it, and none of them may end our note and begin one of its own.
        self.servers.as_ref().and_then(|servers| servers.update()).map(|text| defang(&text))
    }

    /// Gives servers that are still starting their time. The text is for the model.
    pub async fn arrive(&self) -> Option<String> {
        let servers = self.servers.as_ref()?;
        if servers.arrive().await { self.update() } else { None }
    }

    pub fn is_starting(&self) -> bool {
        self.servers.as_ref().is_some_and(|servers| servers.is_starting())
    }

    /// The model no longer knows what it was told.
    pub fn forgotten(&self) {
        if let Some(servers) = &self.servers {
            servers.forgotten();
        }
    }

    /// What this agent may have. `None` is everything.
    pub fn allowed(&self) -> Option<MayUse> {
        self.may_use.clone()
    }

    fn may_use(&self, tool: &dyn Tool) -> bool {
        self.may_use.as_ref().is_none_or(|may_use| may_use(&tool.spec().name, tool.of_server()))
    }

    /// Our own, without the way to servers as long as there is none: it would only be a cost.
    fn offered(&self) -> impl Iterator<Item = &Arc<dyn Tool>> + Clone {
        let has_servers = self.servers.as_ref().is_some_and(|servers| servers.has_any());
        self.own.iter().filter(move |tool| has_servers || !WAY.contains(&tool.spec().name.as_str()))
    }

    /// What comes into the list with the first server.
    pub fn way_to_servers(&self) -> impl Iterator<Item = ToolSpec> {
        self.own.iter().map(|tool| tool.spec()).filter(|spec| WAY.contains(&&*spec.name)).cloned()
    }

    /// What is sent with a request.
    pub fn specs(&self) -> Vec<ToolSpec> {
        let own = self.offered().map(|tool| tool.spec().clone());
        let of_servers = self.servers.as_ref().map(|servers| servers.tools()).unwrap_or_default();
        let of_servers = of_servers.into_iter().filter(|tool| self.may_use(&**tool));
        own.chain(of_servers.map(|tool| tool.spec().clone())).collect()
    }

    /// The tool of a call, listed or not. Its own check of the arguments says what a call without
    /// its description got wrong.
    pub fn take(&self, name: &str) -> Result<Arc<dyn Tool>, String> {
        // Some models put wrappers around a name.
        let bare = name.split("<|").next().unwrap_or(name).trim();
        let bare = bare.strip_prefix("functions.").unwrap_or(bare);
        if let Some(tool) = [name, bare].iter().find_map(|name| self.take_exactly(name)) {
            return Ok(tool);
        }
        // One that could mean two tools means none.
        let near = self.near(bare);
        let own = self.offered().map(|tool| tool.spec().name.clone());
        let names: Vec<String> = own.clone().chain(near.iter().cloned()).collect();
        let mut matching = names.iter().filter(|name| name.eq_ignore_ascii_case(bare));
        if let (Some(only), None) = (matching.next(), matching.next())
            && let Some(tool) = self.take_exactly(only)
        {
            return Ok(tool);
        }
        let what = if bare.is_empty() {
            "The call has no tool name.".into()
        } else {
            format!("There is no tool named {bare}.")
        };
        if !near.is_empty() {
            return Err(format!(
                "{what} Close to it: {}. ToolSearch gives their arguments.",
                near.join(", ")
            ));
        }
        let more = match &self.servers {
            Some(servers) if servers.is_starting() => {
                " A server is still starting. ToolSearch waits for it and finds its tools."
            }
            Some(servers) if servers.has_any() => " ToolSearch finds more.",
            _ => "",
        };
        Err(format!("{what} The tools are: {}.{more}", own.collect::<Vec<_>>().join(", ")))
    }

    fn take_exactly(&self, name: &str) -> Option<Arc<dyn Tool>> {
        let own = self.own.iter().find(|tool| tool.spec().name == name).cloned();
        own.or_else(|| self.servers.as_ref()?.take(name).filter(|tool| self.may_use(&**tool)))
    }

    /// Tools of servers with a name like this one.
    fn near(&self, name: &str) -> Vec<String> {
        let words = name.trim_start_matches("mcp__").replace("__", " ").replace(['_', '-'], " ");
        self.find(&words).into_iter().take(NEAR).map(|spec| spec.name).collect()
    }

    /// Tools of servers that fit `query`: words, or `select:name,name`.
    pub fn find(&self, query: &str) -> Vec<ToolSpec> {
        let found = self.servers.as_ref().map(|servers| servers.find(query)).unwrap_or_default();
        let found = found.into_iter().filter(|tool| self.may_use(&**tool));
        found.map(|tool| tool.spec().clone()).collect()
    }
}

#[cfg(test)]
mod tests {
    use blinkcode_api::{ToolContext, ToolError, ToolOutput};
    use blinkcode_protocol::{Access, McpName};
    use serde_json::{Value, json};

    use super::*;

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
            Ok(ToolOutput::text(""))
        }
    }

    fn tool(name: &str) -> Arc<dyn Tool> {
        Arc::new(Named(ToolSpec { name: name.into(), description: String::new(), input_schema: json!({}) }))
    }

    /// One tool of it is in the list, and all can be called.
    struct Server;

    const ALL: [&str; 3] = ["mcp__git__blame", "mcp__git__log", "mcp__git__push"];

    impl ToolSource for Server {
        fn update(&self) -> Option<String> {
            None
        }
        fn tools(&self) -> Vec<Arc<dyn Tool>> {
            vec![tool(ALL[1])]
        }
        fn take(&self, name: &str) -> Option<Arc<dyn Tool>> {
            ALL.contains(&name).then(|| tool(name))
        }
        fn find(&self, query: &str) -> Vec<Arc<dyn Tool>> {
            let query = query.to_lowercase();
            let fits = |name: &&&str| query.split(' ').any(|word| name.ends_with(word));
            ALL.iter().filter(fits).map(|name| tool(name)).collect()
        }
    }

    fn toolbox() -> Toolbox {
        Toolbox::new(vec![tool("Read"), tool("CallTool")]).with_servers(Some(Arc::new(Server)))
    }

    fn names(specs: &[ToolSpec]) -> Vec<&str> {
        specs.iter().map(|spec| spec.name.as_str()).collect()
    }

    /// MODEL-134, MODEL-137
    #[test]
    fn every_tool_can_be_called_and_the_list_stays() {
        let tools = toolbox();
        let list = tools.specs();
        assert_eq!(names(&list), ["Read", "CallTool", "mcp__git__log"]);
        for (called, found) in [
            ("Read", "Read"),
            ("functions.read<|x|>", "Read"),
            ("mcp__git__blame", "mcp__git__blame"),
            ("MCP__git__Log", "mcp__git__log"),
        ] {
            assert_eq!(tools.take(called).unwrap().spec().name, found);
        }
        assert_eq!(tools.specs(), list);
    }

    #[test]
    fn a_wrong_name_gets_help() {
        let tools = toolbox();
        let error = tools.take("mcp__github__push").err().unwrap();
        assert!(
            error.contains("no tool named mcp__github__push")
                && error.contains("Close to it: mcp__git__push"),
            "{error}"
        );
        let error = tools.take("Teleport").err().unwrap();
        assert!(error.contains("The tools are: Read, CallTool. ToolSearch finds more"), "{error}");
        assert!(!Toolbox::new(vec![tool("Read")]).take("x").err().unwrap().contains("ToolSearch"));
    }

    /// Nobody has had a server yet.
    struct Nothing;

    impl ToolSource for Nothing {
        fn update(&self) -> Option<String> {
            None
        }
        fn has_any(&self) -> bool {
            false
        }
        fn tools(&self) -> Vec<Arc<dyn Tool>> {
            Vec::new()
        }
        fn take(&self, _: &str) -> Option<Arc<dyn Tool>> {
            None
        }
        fn find(&self, _: &str) -> Vec<Arc<dyn Tool>> {
            Vec::new()
        }
    }

    #[test]
    fn without_a_server_the_way_to_them_costs_nothing() {
        let own = || vec![tool("Read"), tool("ToolSearch"), tool("CallTool")];
        let tools = Toolbox::new(own()).with_servers(Some(Arc::new(Nothing)));
        assert_eq!(names(&tools.specs()), ["Read"]);
        assert!(!tools.take("x").err().unwrap().contains("ToolSearch"));
        let tools = Toolbox::new(own()).with_servers(Some(Arc::new(Server)));
        assert_eq!(names(&tools.specs()), ["Read", "ToolSearch", "CallTool", "mcp__git__log"]);
    }

    #[test]
    fn an_agent_gets_a_part() {
        let part = toolbox().part(
            Some(Arc::new(Server)),
            Arc::new(|name: &str, _: Option<&McpName>| name != "Read" && name != "mcp__git__log"),
        );
        assert_eq!(names(&part.specs()), ["CallTool"]);
        assert!(part.take("Read").is_err() && part.take("mcp__git__log").is_err());
        assert!(part.take("mcp__git__blame").is_ok() && part.find("log").is_empty());
        let copy = part.copy();
        assert!(copy.take("mcp__git__log").is_err(), "a copy may use no more than the one it is of");
        let without = toolbox()
            .part(Some(Arc::new(Server)), Arc::new(|name: &str, _: Option<&McpName>| name == "Read"));
        assert!(without.take("mcp__git__blame").is_err() && without.find("blame").is_empty());
    }
}
