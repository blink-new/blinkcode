### Added

- `/fork` goes on in a copy of the session and says what the copy is called, and `/rename` gives the session a name.
- `blinkcode --resume` and `-r` without a session open the list to choose from.

### Changed

- `/undo` has one row for all files that Git ignores. They go back like the others.
- The list of earlier sessions says when they were used and how many prompts they have, and no amounts of money. The session you are in isn't in it.

### Fixed

- A word that begins with `u` is only a word. Before, the first letter could open the list for undo.
- `/resume` with words that fit no session says so in one line, and the session you are in stays open. `blinkcode -c` in a folder without sessions says it and opens nothing.
- After `/resume` the conversation is what you see: what the start has to say stands above it, and a prompt that was undone long ago isn't back in the line.
- A session with nothing but your own `!` commands is kept, under the name of the first one.
- A command that takes longer than `commands.timeoutMs` goes on in the background, as the description of the setting says now. What it writes there is in the undo record, and undo asks before it takes it back.
- What you do yourself with `!` while a command of the agent runs is never taken back without a question.
- Undo only ever touches the folder that was changed. When a session goes on in a copy or another worktree of its project, `/undo` leaves the files there alone and names the folder that the earlier changes are in. A project that was moved or renamed keeps its undo.
- Undo names a file that Git tracks also when an ignore file names it later, and watches a project in Blink Code's own folder also when a folder around it was added.
- What you ran with `!` before the first prompt of a session is told to the model also when you leave and come back.
- `/fork` begins with nothing spent, `/plan` goes back and forth with `/undo` and `/redo`, and `/agents` shows how long agents of an earlier session have worked.
- On Windows the list of sessions and the limits for a day and a month know what happens in a session that is open in another window.
- In a home folder `/undo` says that changes made by commands can't be undone there, instead of "Lost" without a name. "Go back further" is only there when there is another prompt.
- A prompt that came back into the line, because a hook stopped it, comes back once: not again after something else was sent, and never in a copy.
- Undo never watches, counts or offers Blink Code's own files, wherever its folders lie.
- After going back, the last line says how full the conversation is now.
- After `/redo` there is no note any more that files were undone.
