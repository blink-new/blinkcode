//! A tool of a server, as the engine sees it.

use std::sync::{Arc, Weak};

use blinkcode_api::{Tool, ToolContext, ToolError, ToolOutput};
use blinkcode_protocol::{Access, ToolContent, ToolSpec};
use serde_json::{Value, json};

use crate::{connection::CallError, manager::Inner, offer::ToolDef, schema::check_arguments, text::one_line};

pub(crate) struct McpTool {
    spec: ToolSpec,
    def: Arc<ToolDef>,
    mcp: Weak<Inner>,
}

impl McpTool {
    pub(crate) fn new(def: Arc<ToolDef>, mcp: Weak<Inner>) -> Self {
        Self { spec: def.spec(), def, mcp }
    }
}

#[async_trait::async_trait]
impl Tool for McpTool {
    fn spec(&self) -> &ToolSpec {
        &self.spec
    }

    fn prepare(&self, input: Value) -> Result<Value, ToolError> {
        check_arguments(&self.spec.input_schema, &input).map_err(ToolError::Failed)?;
        Ok(input)
    }

    fn access(&self, _input: &Value, _context: &ToolContext) -> Result<Access, ToolError> {
        Ok(Access::Mcp { server: self.def.server.clone(), tool: self.def.part.clone() })
    }

    fn title(&self, input: &Value) -> String {
        let short = |value: &Value| match value {
            Value::String(text) => one_line(text, 80),
            other => one_line(&other.to_string(), 80),
        };
        let first = input.as_object().and_then(|input| input.values().next()).map(short).unwrap_or_default();
        format!("{} › {} {first}", self.def.server, one_line(&self.def.original, 60)).trim_end().to_owned()
    }

    fn runs_in_parallel(&self, _input: &Value) -> bool {
        self.def.read_only
    }

    async fn run(&self, input: Value, context: ToolContext) -> Result<ToolOutput, ToolError> {
        let gone = || ToolError::Failed(format!("the MCP server {:?} is no longer there", self.def.server));
        let mcp = self.mcp.upgrade().ok_or_else(gone)?;
        let server = mcp.by_part(&self.def.server).ok_or_else(gone)?;
        let live = context.live.clone();
        // Nobody may be looking any more.
        let progress = move |text: &str| drop(live.send(format!("{text}\n")));
        let answer = server.call(&self.def, input, &context.cancel, &progress).await;
        let result = answer.map_err(|error| failed(&server.entry.name, error))?;
        let id = format!("{}{}", context.call_id, self.def.part);
        let (content, is_error) = mcp.shelf.result(&id, result, self.def.result_limit);
        if is_error {
            return Err(ToolError::Failed(plain(&content)));
        }
        Ok(ToolOutput { content, ..ToolOutput::default() })
    }
}

pub(crate) fn failed(server: &str, error: CallError) -> ToolError {
    match error {
        CallError::Cancelled => ToolError::Interrupted(format!(
            "the MCP server {server:?} was told to stop; it may have partly run"
        )),
        CallError::Refused(reason) => ToolError::Failed(reason),
        CallError::SignIn(_) => ToolError::Failed(format!(
            "nothing was run: the MCP server {server:?} needs a sign-in. The user can do it in `/mcp`"
        )),
        CallError::Broken(reason) => ToolError::Failed(format!(
            "the MCP server {server:?} gave no usable answer: {reason}. The call may have run, so look before you \
             send it again"
        )),
    }
}

fn plain(content: &[ToolContent]) -> String {
    let texts: Vec<&str> = content
        .iter()
        .map(|part| match part {
            ToolContent::Text { text } => text.as_str(),
            ToolContent::Image { .. } => "[picture]",
        })
        .collect();
    texts.join("\n")
}

/// Lists what servers have to read. From memory, so it touches nothing.
pub(crate) struct ListResources {
    spec: ToolSpec,
    mcp: Weak<Inner>,
}

/// Reads one resource, by asking its server.
pub(crate) struct ReadResource {
    spec: ToolSpec,
    mcp: Weak<Inner>,
}

const SHOWN_RESOURCES: usize = 200;

impl ListResources {
    pub(crate) fn new(mcp: Weak<Inner>) -> Self {
        let spec = ToolSpec {
            name: "ListMcpResources".into(),
            description: "List the resources (documents and data) that MCP servers offer. Read one with \
                          ReadMcpResource."
                .into(),
            input_schema: json!({"type": "object", "properties": {
                "server": {"type": "string", "description": "Only this server"},
                "query": {"type": "string", "description": "Only resources whose address, title or description has this text"}
            }}),
        };
        Self { spec, mcp }
    }
}

#[async_trait::async_trait]
impl Tool for ListResources {
    fn spec(&self) -> &ToolSpec {
        &self.spec
    }

    fn prepare(&self, input: Value) -> Result<Value, ToolError> {
        check_arguments(&self.spec.input_schema, &input).map_err(ToolError::Failed)?;
        Ok(input)
    }

    fn access(&self, _input: &Value, _context: &ToolContext) -> Result<Access, ToolError> {
        Ok(Access::None)
    }

    fn title(&self, input: &Value) -> String {
        input.get("server").and_then(Value::as_str).map(|server| one_line(server, 80)).unwrap_or_default()
    }

    fn runs_in_parallel(&self, _input: &Value) -> bool {
        true
    }

    async fn run(&self, input: Value, _context: ToolContext) -> Result<ToolOutput, ToolError> {
        let mcp = self.mcp.upgrade().ok_or_else(|| ToolError::Failed("there are no MCP servers".into()))?;
        let text = |key: &str| input.get(key).and_then(Value::as_str).unwrap_or_default().to_lowercase();
        let (server, query) = (text("server"), text("query"));
        let found: Vec<String> = mcp
            .resources()
            .into_iter()
            .filter(|resource| server.is_empty() || resource.server.to_lowercase() == server)
            .map(|resource| {
                format!(
                    "{} | {} | {} | {}",
                    resource.server, resource.uri, resource.title, resource.description
                )
            })
            .filter(|line| line.to_lowercase().contains(&query))
            .collect();
        let mut lines = vec!["server | uri | title | description".to_owned()];
        lines.extend(found.iter().take(SHOWN_RESOURCES).cloned());
        match found.len() {
            0 => return Ok(ToolOutput::text("no resource matches")),
            count if count > SHOWN_RESOURCES => {
                lines.push(format!("[{} more. Narrow it down with `query`]", count - SHOWN_RESOURCES));
            }
            _ => {}
        }
        Ok(ToolOutput::text(lines.join("\n")))
    }
}

impl ReadResource {
    pub(crate) fn new(mcp: Weak<Inner>) -> Self {
        let spec = ToolSpec {
            name: "ReadMcpResource".into(),
            description:
                "Read one resource of an MCP server. The server reads it; it is not a file on this machine."
                    .into(),
            input_schema: json!({"type": "object", "required": ["server", "uri"], "properties": {
                "server": {"type": "string", "description": "The server, as ListMcpResources names it"},
                "uri": {"type": "string", "description": "The address of the resource"}
            }}),
        };
        Self { spec, mcp }
    }
}

#[async_trait::async_trait]
impl Tool for ReadResource {
    fn spec(&self) -> &ToolSpec {
        &self.spec
    }

    fn prepare(&self, input: Value) -> Result<Value, ToolError> {
        check_arguments(&self.spec.input_schema, &input).map_err(ToolError::Failed)?;
        Ok(input)
    }

    fn access(&self, input: &Value, _context: &ToolContext) -> Result<Access, ToolError> {
        let name = input.get("server").and_then(Value::as_str).unwrap_or_default();
        let server = self.mcp.upgrade().and_then(|mcp| mcp.by_name(name));
        let part = server.map(|server| server.part.clone()).ok_or_else(|| {
            ToolError::Failed(format!("there is no MCP server named {name:?}. ListMcpResources shows them"))
        })?;
        Ok(Access::Mcp { server: part, tool: self.spec.name.clone() })
    }

    fn title(&self, input: &Value) -> String {
        let text = |key: &str| input.get(key).and_then(Value::as_str).unwrap_or_default();
        one_line(&format!("{} › {}", text("server"), text("uri")), 120)
    }

    fn runs_in_parallel(&self, _input: &Value) -> bool {
        true
    }

    async fn run(&self, input: Value, context: ToolContext) -> Result<ToolOutput, ToolError> {
        let text = |key: &str| input.get(key).and_then(Value::as_str).unwrap_or_default();
        let (name, uri) = (text("server"), text("uri"));
        let server = self.mcp.upgrade().and_then(|mcp| Some((mcp.by_name(name)?, mcp)));
        let (server, mcp) =
            server.ok_or_else(|| ToolError::Failed(format!("there is no MCP server named {name:?}")))?;
        let content = mcp.read(&server, uri, &context.call_id, &context.cancel).await;
        content
            .map(|content| ToolOutput { content, ..ToolOutput::default() })
            .map_err(|error| failed(name, error))
    }
}
