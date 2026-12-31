### Fixed

- `blinkcode mcp add name npx -y server` works without `--`, as many servers print it.
- A `timeout` or `startupTimeout` of an MCP server below 1,000 counts as seconds, because several servers print it that way.
