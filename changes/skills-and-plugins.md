### Security

- A file that a skill or a command names with `@` is attached only when reading it needs no question. Before, a skill of somebody else could put a file of yours into the request.
- A list of tools in an agent or a skill always limits. One that can't be read, or with names in lower case or as Claude Code has them, took nothing away before.

### Added

- Plugins made for Claude Code work as they are: also those that only their marketplace describes, with links between folders, and with language servers of their own. What this version can't use is said once, at the install.
- `blinkcode plugin install` takes the version a project asks for, and says so when a newer one exists.
- `model`, `effort` and `hooks` in the head of a skill count while it is in use.

### Fixed

- Commands and agents in files such as `reader.md` or `rename.md` are found. They were taken for a `README.md`.
