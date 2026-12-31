### Changed

- Your own MCP servers work in every project without a question. Each starts in a folder of its own, where no project can put another program behind `npx` or `uvx`, and learns the project's folder from us. A server that has to start in the project says so with `cwd` in its entry, or with a path such as `./server.js`; `blinkcode mcp get NAME` shows where it starts.
- `blinkcode mcp list` shows each server as soon as it answers and waits ten seconds at most. `mcp import` says in one line for each program what it added.
