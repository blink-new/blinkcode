### Fixed

- **On Linux, Git works again when you start in your home folder and have no `~/.gitconfig`.** Every Git command of the agent failed there with "unknown error occurred while reading the configuration files", and so did your own in another terminal while the agent's command ran.
- On Linux, a login shell that starts while a command of the agent runs in your home folder reads your `~/.profile` again.
- On Linux, a commit that the agent makes in `~/.claude` or `~/.agents` no longer contains empty files, such as `AGENTS.md`, that you never had.
