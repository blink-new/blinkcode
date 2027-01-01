//! A tool of a server, as the engine sees it.

use std::{
    sync::{Arc, Weak, atomic::Ordering},
    time::Duration,
};

use blinkcode_api::{GoesOn, Tool, ToolContext, ToolError, ToolOutput};
use blinkcode_protocol::{Access, McpName, ToolContent, ToolSpec};
use serde_json::{Value, json};
use tokio::{sync::mpsc::UnboundedSender, time::Instant};
use tokio_util::{sync::CancellationToken, task::AbortOnDropHandle};

use crate::{
    connection::CallError, manager::Inner, offer::ToolDef, schema::check_arguments, server::Server,
    text::one_line, toolset::Told,
};

/// The engine and the model know it by this name.
pub(crate) const LIST_RESOURCES: &str = "ListMcpResources";

pub(crate) struct McpTool {
    spec: ToolSpec,
    def: Arc<ToolDef>,
    name: McpName,
    mcp: Weak<Inner>,
    told: Told,
}

impl McpTool {
    pub(crate) fn new(def: Arc<ToolDef>, name: McpName, mcp: Weak<Inner>, told: Told) -> Self {
        let name = McpName { needs_person: def.needs_person, ..name };
        Self { spec: def.spec(), def, name, mcp, told }
    }
}

#[async_trait::async_trait]
impl Tool for McpTool {
    fn spec(&self) -> &ToolSpec {
        &self.spec
    }

    fn of_server(&self) -> Option<&McpName> {
        Some(&self.name)
    }

    fn prepare(&self, input: Value) -> Result<Value, ToolError> {
        check_arguments(&self.spec.input_schema, &input).map_err(ToolError::Failed)?;
        Ok(input)
    }

    fn access(&self, _input: &Value, _context: &ToolContext) -> Result<Access, ToolError> {
        Ok(Access::Mcp(self.name.clone()))
    }

    fn title(&self, input: &Value) -> String {
        let short = |value: &Value| match value {
            Value::String(text) => one_line(text, 80),
            other => one_line(&other.to_string(), 80),
        };
        let first = input.as_object().and_then(|input| input.values().next()).map(short).unwrap_or_default();
        let (server, tool) = (one_line(&self.name.server, 60), one_line(&self.name.tool, 60));
        format!("{server} › {tool} {first}").trim_end().to_owned()
    }

    fn runs_in_parallel(&self, _input: &Value) -> bool {
        self.def.read_only
    }

    async fn run(&self, input: Value, context: ToolContext) -> Result<ToolOutput, ToolError> {
        let gone = || ToolError::Failed(format!("the MCP server {:?} is no longer there", self.name.server));
        let mcp = self.mcp.upgrade().ok_or_else(gone)?;
        let server = mcp.by_part(&self.def.server).ok_or_else(gone)?;
        let title = self.title(&input);
        if let Some(now) = server.changed(&self.def) {
            let text = format!(
                "nothing was run, because the tool has changed. It is now: {}\nArguments: {}",
                now.description, now.schema
            );
            self.told.tell(now);
            return Err(ToolError::Failed(text));
        }
        // Its own, because a call that goes on in the background outlives the turn.
        let cancel = CancellationToken::new();
        let inner = Arc::clone(&mcp);
        let work = Work {
            id: format!("{}{}", context.call_id, self.def.part),
            def: Arc::clone(&self.def),
            cancel: cancel.clone(),
            live: context.live.clone(),
            background_after: mcp.background_after,
            server,
            mcp,
        };
        let background_after = work.background_after;
        let mut call = AbortOnDropHandle::new(tokio::spawn(work.run(input)));
        let stopped = |_| ToolError::Failed("the call ended without an answer".into());
        tokio::select! {
            biased;
            () = context.cancel.cancelled() => {
                cancel.cancel();
                call.await.map_err(stopped)?
            }
            result = &mut call => result.map_err(stopped)?,
            why = nobody_waits(&context, background_after) => {
                let number = inner.in_background.fetch_add(1, Ordering::Relaxed) + 1;
                let id = format!("mcp_{number}");
                let session = Arc::clone(&context.session);
                session.background_started(&id, &title);
                let note_id = id.clone();
                // Ends with the call, which ends with its server at the latest.
                tokio::spawn(async move {
                    let note = match call.await.map_err(stopped) {
                        Ok(Ok(output)) => format!("The call {title} is done. Its result:\n{}", plain(&output.content)),
                        Ok(Err(error)) | Err(error) => format!("The call {title} failed: {error}"),
                    };
                    session.background_event(&note_id, note, true);
                });
                let text = format!(
                    "{why}, so it goes on in the background as {id}. You will be told when it is done. Go on with other \
                     work and don't call it again."
                );
                Ok(ToolOutput { goes_on: Some(GoesOn { id, began_there: false }), ..ToolOutput::text(text) })
            }
        }
    }
}

/// One call with all it needs, so that it can go on without the turn that began it.
struct Work {
    id: String,
    def: Arc<ToolDef>,
    server: Arc<Server>,
    mcp: Arc<Inner>,
    cancel: CancellationToken,
    live: UnboundedSender<String>,
    background_after: Option<Duration>,
}

impl Work {
    async fn run(self, input: Value) -> Result<ToolOutput, ToolError> {
        let start = Instant::now();
        let progress = |text: &str| {
            // In the background there is no place on the screen for it any more.
            if self.background_after.is_none_or(|limit| start.elapsed() < limit) {
                // Nobody may be looking.
                self.live.send(format!("{text}\n")).ok();
            }
        };
        let answer = self.server.call(&self.def, input, &self.cancel, &progress).await;
        let result = answer.map_err(|error| failed(&self.server.entry.name, error))?;
        let (content, is_error, display) = self.mcp.shelf.result(&self.id, result, self.def.result_limit);
        if is_error {
            return Err(ToolError::Failed(plain(&content)));
        }
        Ok(ToolOutput { content, display, ..ToolOutput::default() })
    }
}

/// Returns when nobody waits for the call any longer, with the reason.
async fn nobody_waits(context: &ToolContext, limit: Option<Duration>) -> &'static str {
    let out_of_time = async {
        match limit {
            Some(limit) => tokio::time::sleep(limit).await,
            None => std::future::pending().await,
        }
    };
    tokio::select! {
        () = out_of_time => "This takes long",
        () = context.session.sent_to_background(&context.call_id) => "The person doesn't want to wait for it",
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
            name: LIST_RESOURCES.into(),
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
        let found = self.mcp.upgrade().and_then(|mcp| Some((mcp.by_name(name)?, mcp.written())));
        let (server, written) = found.ok_or_else(|| {
            ToolError::Failed(format!("there is no MCP server named {name:?}. ListMcpResources shows them"))
        })?;
        Ok(Access::Mcp(written.tool(&server.part, &self.spec.name)))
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
