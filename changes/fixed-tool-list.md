### Changed

- The list of tools stays the same for a whole session, so using a new tool no longer makes the provider read the conversation again at full price.
- With many MCP servers each step costs far less: above 5,000 tokens, or a tenth of the context window, the model gets the names of their tools with one line for each, and looks up the ones it needs. Before, a model with a large window got up to 90 whole descriptions at every step.

### Fixed

- MCP servers that start slowly, such as those run with `npx` or `uvx`, can be used in the same session: the model waits for them when it needs them, for up to 2 minutes.
