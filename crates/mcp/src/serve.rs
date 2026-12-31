use std::{borrow::Cow, sync::Arc, time::Duration};

use blinkcode_protocol::{ToolCall, ToolContent, ToolResult, ToolSpec};
use rmcp::{
    ErrorData, RoleServer, ServerHandler, ServiceExt,
    model::{
        self, CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Implementation,
        ListToolsResult, PaginatedRequestParams, ServerCapabilities, ServerConfig as Info, ToolAnnotations,
    },
    service::RequestContext,
    transport::async_rw::AsyncRwTransport,
};
use serde_json::Value;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio_util::{sync::CancellationToken, task::TaskTracker};

use crate::Error;

/// How long calls have to clean up after the other side hung up.
const LAST_WORK: Duration = Duration::from_secs(5);

/// A tool as another program sees it.
#[derive(Debug, Clone, PartialEq)]
pub struct Offered {
    pub spec: ToolSpec,
    /// A hint for the other program. Nothing here depends on it.
    pub read_only: bool,
}

/// The tools `blinkcode mcp serve` offers. This crate only translates: everything that decides about
/// a call happens in `call`, where a session decides about its own.
#[async_trait::async_trait]
pub trait Toolbox: Send + Sync {
    fn tools(&self) -> Vec<Offered>;

    /// Run one call, inside the rules of the person. A refusal is a result with `is_error`.
    async fn call(&self, call: ToolCall, cancel: CancellationToken) -> ToolResult;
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
    let running = TaskTracker::new();
    let box_server = BoxServer { toolbox, ended: ended.clone(), running: running.clone() };
    let failed =
        |reason: String| Error::Invalid(format!("the program that started this doesn't speak MCP: {reason}"));
    let service = box_server.serve(AsyncRwTransport::new_server(input, output)).await;
    let result = match service {
        Ok(service) => service.waiting().await.map(drop).map_err(|error| failed(error.to_string())),
        // Hung up before the first word: nothing to do.
        Err(rmcp::service::ServerInitializeError::ConnectionClosed(_)) => Ok(()),
        Err(error) => Err(failed(crate::text::one_line(&error.to_string(), 300))),
    };
    // A command that still runs must not outlive the one who asked for it.
    ended.cancel();
    running.close();
    tokio::time::timeout(LAST_WORK, running.wait()).await.ok();
    result
}

struct BoxServer {
    toolbox: Arc<dyn Toolbox>,
    ended: CancellationToken,
    running: TaskTracker,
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
        let tools = self.toolbox.tools().into_iter().map(|Offered { spec, read_only }| {
            let schema = spec.input_schema.as_object().cloned().unwrap_or_default();
            model::Tool::new(Cow::Owned(spec.name), Cow::Owned(spec.description), schema)
                .with_annotations(ToolAnnotations::new().read_only(read_only))
        });
        Ok(ListToolsResult::with_all_items(tools.collect()))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        if !self.toolbox.tools().iter().any(|tool| tool.spec.name == request.name) {
            return Err(ErrorData::invalid_params(format!("there is no tool {:?}", request.name), None));
        }
        let call = ToolCall {
            id: format!("mcp_{}", context.id),
            name: request.name.into_owned(),
            arguments: Value::Object(request.arguments.unwrap_or_default()).to_string(),
        };
        // Ends with the request or with the connection, whichever comes first.
        let (toolbox, cancel, ended) =
            (Arc::clone(&self.toolbox), context.ct.child_token(), self.ended.clone());
        let work = self.running.spawn(async move {
            let run = toolbox.call(call, cancel.clone());
            tokio::pin!(run);
            tokio::select! {
                result = &mut run => return result,
                () = ended.cancelled() => cancel.cancel(),
            }
            run.await
        });
        let result = work.await.map_err(|_| ErrorData::internal_error("the call broke off", None))?;
        let content = result.content.into_iter().map(block).collect();
        let answer =
            if result.is_error { CallToolResult::error(content) } else { CallToolResult::success(content) };
        Ok(CallToolResponse::Complete(answer))
    }
}
