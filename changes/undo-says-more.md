### Added

- The name of a session stands in the first row.

### Changed

- The list of earlier sessions doesn't count prompts that were taken back.
- "Go back further" says for each prompt what going back to exactly there would bring back. Before, a turn with two prompts had its number at the second one.
- `/undo` says when a commit was made since then: it takes the files back, and the commit stays.
- `/undo` says how many ignored files go back, and ctrl+o shows the names of all files.
- After going back, a line says how many files were restored and how many were removed. Before, it said of a new file that was removed: "1 file is back".
- A turn whose files were taken back says "undone" and offers no `/undo`, until `/redo` brings them back.

### Fixed

- `/diff turn` shows the files as they were before the turn and after it. Before, it strung the single edits together, with lines that a later edit had changed again.
- Undo asks about what a command changed after Blink Code was closed, also when only something that the command had started went on. The next session in the folder ends the watch, so later changes of your own are not taken for its work.
- On Windows, a damaged list of sessions that a second window had open stayed on the disk for good. It goes with the next start.
