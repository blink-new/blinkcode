### Changed

- `/doctor` has a page of its own with only what doesn't work, each thing once and with what to do. `/status` shows the session.
- The start page says what waits for you: `4 servers need a sign-in, 3 don't work · /mcp`.

### Fixed

- `/status`, `/doctor`, `/mcp` and `blinkcode doctor` say the same about each MCP server. One that starts when it is used no longer counts as connected.
- A hook whose script isn't there is named from the start, and not only on `/hooks`.
