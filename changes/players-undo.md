### Added

- `/fork` goes on in a copy of the session, and `/rename` gives the session a name.

### Changed

- `/undo` counts the files that Git ignores and doesn't list them one by one. They go back like the others.
- The list of earlier sessions says when they were used, and no amounts of money.

### Fixed

- A word that begins with `u` is only a word. Before, the first letter could open the list for undo.
- `/resume` with words that fit no session says so in one line, and the session you are in stays open. `blinkcode -c` in a folder without sessions says it and opens nothing.
- After `/resume` the conversation is what you see: what the start has to say stands above it, and a prompt that was undone long ago isn't back in the line.
- Undo never watches, counts or offers Blink Code's own files, wherever its folders lie.
- After going back, the last line says how full the conversation is now.
- After `/redo` there is no note any more that files were undone.
