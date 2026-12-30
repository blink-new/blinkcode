use std::{borrow::Cow, sync::Arc, time::Duration};

use blinkcode_api::{Tool, ToolContext, ToolError};
use blinkcode_protocol::{Access, ToolContent};
use rmcp::{
    ErrorData, RoleServer, ServerHandler, ServiceExt,
    model::{
        self, CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Implementation,
        ListToolsResult, PaginatedRequestParams, ServerCapabilities, ServerConfig as Info, ToolAnnotations,
    },
    service::RequestContext,
    transport::async_rw::AsyncRwTransport,
};
use serde_json::{Map, Value};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    sync::RwLock,
};
use tokio_util::sync::CancellationToken;

use crate::Error;

/// How long calls have to clean up after the other side hung up.
const LAST_WORK: Duration = Duration::from_secs(2);

/// The tools `blinkcode mcp serve` offers, and the gate in front of them.
#[async_trait::async_trait]
pub trait Toolbox: Send + Sync {
    fn tools(&self) -> Vec<Arc<dyn Tool>>;

    /// What a call is judged by and runs with.
    fn context(&self, call_id: &str, cancel: CancellationToken) -> ToolContext;

    /// Decide on a call. Every one comes through here with what it needs, and an `Err` refuses it
    /// with the reason, so a program that connects to us has no more rights than the person's
    /// rules give. The context may be changed, for example to confine a command.
    async fn admit(
        &self,
        tool: &str,
        input: &Value,
        access: &Access,
        context: &mut ToolContext,
    ) -> Result<(), String>;
}

/// Speak MCP on standard input and output until the other side hangs up. Nothing else in the
/// program may write to standard output meanwhile.
pub async fn serve_stdio(toolbox: Arc<dyn Toolbox>) -> Result<(), Error> {
    serve(toolbox, tokio::io::stdin(), tokio::io::stdout()).await
}

/// The same on any two streams.
pub async fn serve(
    toolbox: Arc<dyn Toolbox>,
    input: impl AsyncRead + Send + Unpin + 'static,
    output: impl AsyncWrite + Send + Unpin + 'static,
) -> Result<(), Error> {
    let ended = CancellationToken::new();
    let box_server = BoxServer { toolbox, ended: ended.clone(), one_at_a_time: Arc::default() };
    let turns = Arc::clone(&box_server.one_at_a_time);
    let failed =
        |reason: String| Error::Invalid(format!("the program that started this doesn't speak MCP: {reason}"));
    let running = box_server.serve(AsyncRwTransport::new_server(input, output)).await;
    let result = match running {
        Ok(running) => running.waiting().await.map(drop).map_err(|error| failed(error.to_string())),
        // Hung up before the first word: nothing to do.
        Err(rmcp::service::ServerInitializeError::ConnectionClosed(_)) => Ok(()),
        Err(error) => Err(failed(crate::text::one_line(&error.to_string(), 300))),
    };
    // A command that still runs must not outlive the one who asked for it.
    ended.cancel();
    tokio::time::timeout(LAST_WORK, turns.write()).await.ok();
    result
}

struct BoxServer {
    toolbox: Arc<dyn Toolbox>,
    ended: CancellationToken,
    /// Calls that change something wait for each other; those that only read run side by side.
    one_at_a_time: Arc<RwLock<()>>,
}

impl BoxServer {
    async fn call(
        &self,
        name: &str,
        input: Value,
        id: &str,
        cancel: CancellationToken,
    ) -> Result<CallToolResult, ErrorData> {
        let tools = self.toolbox.tools();
        let Some(tool) = tools.iter().find(|tool| tool.spec().name == name) else {
            return Err(ErrorData::invalid_params(format!("there is no tool {name:?}"), None));
        };
        let refused = |text: String| Ok(CallToolResult::error(vec![ContentBlock::text(text)]));
        let input = match tool.prepare(input) {
            Ok(input) => input,
            Err(error) => return refused(error.to_string()),
        };
        let (_read, _write);
        if tool.runs_in_parallel(&input) {
            _read = self.one_at_a_time.read().await;
        } else {
            _write = self.one_at_a_time.write().await;
        }
        if cancel.is_cancelled() {
            return refused("interrupted before it ran".into());
        }
        let mut context = self.toolbox.context(id, cancel);
        let access = match tool.access(&input, &context) {
            Ok(access) => access,
            Err(error) => return refused(error.to_string()),
        };
        if let Err(reason) = self.toolbox.admit(name, &input, &access, &mut context).await {
            return refused(format!("not allowed: {reason}"));
        }
        Ok(match tool.run(input, context).await {
            Ok(output) => {
                let content = output.content.into_iter().map(block).collect();
                // A command that failed still has output to read.
                if output.is_error {
                    CallToolResult::error(content)
                } else {
                    CallToolResult::success(content)
                }
            }
            Err(ToolError::Failed(text) | ToolError::Interrupted(text)) => {
                CallToolResult::error(vec![ContentBlock::text(text)])
            }
        })
    }
}

fn block(content: ToolContent) -> ContentBlock {
    match content {
        ToolContent::Text { text } => ContentBlock::text(text),
        ToolContent::Image { media_type, data } => ContentBlock::image(data, media_type),
    }
}

impl ServerHandler for BoxServer {
    fn get_info(&self) -> Info {
        let mut info = Info::new(ServerCapabilities::builder().enable_tools().build());
        info.server_info =
            Implementation::new("blinkcode", env!("CARGO_PKG_VERSION")).with_title("Blink Code");
        info
    }

    async fn list_tools(
        &self,
        _page: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        let tools = self.toolbox.tools().into_iter().map(|tool| {
            let spec = tool.spec();
            let schema = spec.input_schema.as_object().cloned().unwrap_or_default();
            let read_only = tool.runs_in_parallel(&Value::Object(Map::new()));
            model::Tool::new(Cow::Owned(spec.name.clone()), Cow::Owned(spec.description.clone()), schema)
                .with_annotations(ToolAnnotations::new().read_only(read_only))
        });
        Ok(ListToolsResult::with_all_items(tools.collect()))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        // Ends with the request or with the connection, whichever comes first.
        let cancel = context.ct.child_token();
        let watch = {
            let (cancel, ended) = (cancel.clone(), self.ended.clone());
            tokio_util::task::AbortOnDropHandle::new(tokio::spawn(async move {
                ended.cancelled().await;
                cancel.cancel();
            }))
        };
        let input = Value::Object(request.arguments.unwrap_or_default());
        let result = self.call(&request.name, input, &format!("mcp_{}", context.id), cancel).await;
        drop(watch);
        result.map(CallToolResponse::Complete)
    }
}
