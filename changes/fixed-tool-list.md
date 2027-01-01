### Changed

- The list of tools stays the same for a whole session, so using a new tool no longer makes the provider read the conversation again at full price.
- With many MCP servers a request is much smaller: above 5,000 tokens, or a tenth of the context window, the model gets the names of their tools with one line for each, and looks up the ones it needs. With 80 tools the first request went from 24,600 tokens to 5,700, and the same jobs cost 41% less with GLM 5.3 Flash.
- A model that reads again what it knows for a twentieth of the price or less, such as DeepSeek V4.1 Flash or Kimi K3.2 Flash, keeps up to 25,000 tokens of descriptions, because a search would only cost it time.

### Fixed

- A model that searches for a tool which stands in its list hears that it can call it directly, and no longer that no tool fits.
- "Put this into my notes" goes to the MCP server with your notes, if you have one. Two small models put it into the notes Blink Code keeps for itself.
- MCP servers that start slowly, such as those run with `npx` or `uvx`, can be used in the same session: the model waits for them when it needs them, for up to 2 minutes.
