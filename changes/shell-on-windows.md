### Changed

- On Windows, hooks and the status line run in the Bash of Git for Windows, as in Claude Code, and in PowerShell where Git isn't installed. Before, they ran in `cmd`, where a script such as `"$CLAUDE_PROJECT_DIR"/.claude/hooks/guard.sh` failed. A line for `cmd` needs a small change: write `$HOME` for `%USERPROFILE%`, and paths with `/` or in quotes, or hand it to `cmd` with `cmd //c "…"`. Git's Bash can't start a `.cmd` file when its path and something you hand to it both have a space, so give it a path without one.
- On Windows without Git, a hook before a call that fails in PowerShell refuses the call, as in Claude Code, because it is probably a guard written for Bash. Before, the call went on. `"onFailure": "continue"` lets it go on, and `"shell": "powershell"` says that a hook is meant for PowerShell.

### Fixed

- On Windows, `"shell": "bash"` at a hook takes the Bash of Git, never that of WSL, and `"shell": "powershell"` takes PowerShell 7 where it is installed.
- On Windows, `CLAUDE_CODE_GIT_BASH_PATH` names the Bash for the agent's commands, for hooks and for the status line, if yours isn't where Git puts it.
- A hook for PowerShell can name its script with `${CLAUDE_PROJECT_DIR}`, and `/trust` shows that script and asks again when it changes.
- A hook in PowerShell that ends with 2 stops the call. Before, its no was taken for a mistake in the hook, and the call went on.
