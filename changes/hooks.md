### Security

- A hook that guards files can no longer be passed by with `~/.env` or `../x`: it is told the whole path of every file.
- When a `PermissionRequest` hook says yes to other arguments, those are run, after your rules have looked at them. Before, the first arguments ran, which nobody had allowed.

### Added

- Hooks of the kinds `prompt`, `agent` and `mcp_tool`: ask a small model, send a small agent that looks for itself, or call a tool of an MCP server. The yes of a model never allows anything your rules don't.
- Hooks for more moments: before the text of a command goes in, when the model changes, when a step is added or done, when files, settings or the folder change, when instructions are read, and to prepare a project with `--init`, `--init-only` and `--maintenance`.
- Hooks are told all the fields that Claude Code documents, such as `stdout`, `structuredPatch`, `prompt_id` and `agent_type`.

### Fixed

- Matchers such as `Explore`, `Agent`, and `Edit|Write` for the patches of GPT models fire now.
- On Windows, a hook whose line has quotes runs, also from a folder with a space in its name.
- A `SessionStart` hook that says stop also stops the first prompt after an unfinished session was offered.
