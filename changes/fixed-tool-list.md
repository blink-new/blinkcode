### Changed

- The list of tools stays the same for a whole session, so using a new tool no longer makes the provider read the conversation again at full price.
- Many MCP tools are only named to the model, which looks one up when it needs it. All of them are described when they take less than a tenth of the context window, and never more than 8,000 tokens.

### Fixed

- MCP servers that start slowly, such as those run with `npx` or `uvx`, can be used in the same session: the model waits for them when it needs them, for up to 2 minutes.
