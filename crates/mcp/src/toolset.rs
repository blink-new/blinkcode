use std::sync::Arc;

use blinkcode_api::Tool;

/// When only the names of tools are given, and the model loads the ones it needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolSearch {
    /// When the descriptions together pass this share of the context window, in percent.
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
#[derive(Clone, Default)]
pub struct Toolset {
    _private: (),
}

impl Toolset {
    /// Take in what changed on the servers. Call it between turns, never inside one: calls that
    /// run keep the tool they started with. The text, when there is one, tells the model what
    /// changed and belongs in the next message.
    pub fn update(&self) -> Option<String> {
        None
    }

    /// For the next request, in a fixed order. Includes `ToolSearch` when tools are hidden, and
    /// `ListMcpResources` and `ReadMcpResource` when a server has resources.
    pub fn tools(&self) -> Vec<Arc<dyn Tool>> {
        Vec::new()
    }
}
