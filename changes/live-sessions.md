### Added
- `blinkcode agents` lists every open session, also those in other windows and scripts: what each one does, what it waits for, and what it has cost. `blinkcode agents show <id>` prints one of them.
- `/rewind` goes back to any prompt of the session, and says how many prompts the conversation loses.
- `/resume` with an id, a name or a word that was said, and `/fork`, `/rename` and `/export` from inside a session.
- `blinkcode sessions` lists, exports, imports, renames, archives and deletes sessions from the shell, and brings deleted ones back.
- A session that is already open in another window can be opened a second time. It shows the whole conversation, and what you say there goes on in a copy.
- `sessions.undoMegabytes` sets how much disk space a project may use for undo.

### Changed
- A session comes back with its model, effort, mode and to-do list. A mode that asks less comes back only where you chose it yourself, in a folder you trust, and `bypass` never does.

### Fixed
- The first search in old sessions waits until all of them have been read. Before, it could say that nothing fits.
- A prompt planned with `/schedule` comes only in the session it was planned in, not a second time in a copy.
- What another session's sandbox holds in the project for a moment is no longer taken for the work of a command.
