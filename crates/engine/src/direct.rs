//! Calls that another program makes, and not a model. They go the same way as every call of a
//! model, through the same code: hooks, permission, confinement, and what hides keys.

use std::sync::Arc;

use blinkcode_protocol::{ToolCall, ToolContent, ToolResult};
use tokio_util::sync::CancellationToken;

use crate::{Session, lock};

impl Session {
    /// Runs one call and gives its result. Calls that only read run side by side; one that changes
    /// something runs alone, after those before it. A refusal is a result with `is_error`.
    pub async fn call(&self, call: ToolCall, cancel: &CancellationToken) -> ToolResult {
        let ready = match self.host.understand(&call) {
            Ok(ready) => ready,
            Err(reason) => return self.host.turn_away(&call, &reason),
        };
        let (host, turns, cancel) = (Arc::clone(&self.host), Arc::clone(&self.turns), cancel.clone());
        // On its own, so that a caller that goes away doesn't cut a change in two.
        let running = tokio::spawn(async move {
            let (_read, _write);
            if ready.only_reads {
                _read = turns.read().await;
            } else {
                _write = turns.write().await;
            }
            let mut result = Arc::clone(&host).run_one(ready, cancel).await;
            if let Some(text) = lock(&host.stopped).take() {
                let text = format!("A hook of the person wants the work to stop here: {text}");
                result.content.push(ToolContent::Text { text });
            }
            result
        });
        running.await.unwrap_or_else(|_| self.host.refuse(&call, "The tool stopped by itself."))
    }
}
