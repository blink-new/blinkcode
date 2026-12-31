### Security

- The key of an MCP server goes to the system keychain, and the settings hold only a reference to it. Keys that an earlier version wrote into your own settings files are moved at the next start.
- `blinkcode uninstall --data` also removes the saved sign-ins of MCP servers.

### Fixed

- On Windows, a saved sign-in or key no longer gets lost when several of our programs save at once.
