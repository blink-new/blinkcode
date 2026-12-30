use std::sync::Arc;

use blinkcode_api::{Tool, ToolContext};
use blinkcode_protocol::Access;
use tokio_util::sync::CancellationToken;

use crate::Error;

/// The tools `blinkcode mcp serve` offers, and the gate in front of them.
#[async_trait::async_trait]
pub trait Toolbox: Send + Sync {
    fn tools(&self) -> Vec<Arc<dyn Tool>>;

    /// Decide on a call and give it what it runs with. Every call comes through here with what
    /// it needs, and an `Err` refuses it with the reason, so a program that connects to us has
    /// no more rights than the person's rules give.
    async fn admit(
        &self,
        call_id: &str,
        tool: &str,
        access: &Access,
        cancel: CancellationToken,
    ) -> Result<ToolContext, String>;
}

/// Speak MCP on standard input and output until the other side hangs up. Nothing else in the
/// program may write to standard output meanwhile.
pub async fn serve_stdio(_toolbox: Arc<dyn Toolbox>) -> Result<(), Error> {
    Err(Error::Invalid("this version can't be used as an MCP server yet".into()))
}
