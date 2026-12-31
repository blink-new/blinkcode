### Added

- `ctrl+o` opens all of what is cut short on a page: the arrows scroll, long lines go on in the next row, `/` finds words and counts every place, and Esc closes it.
- `/search` goes through the whole conversation.
- `/agents` shows the agents that you have written, and ours.
- "↓ end" at the right says that you have scrolled up. A click on it goes to the end.

### Changed

- A small change stays open when its turn is over.
- What the model thought goes when the next step comes. `/view verbose` keeps it.
- Esc closes the list of agents, whatever was typed in it.
- `?` shows the keys in columns, those that matter most first. `/help` has all of them.
- The clock of a turn rests while a question waits for you.
- A question about a file names its folder too.
- In a narrow window the name of a model loses its end, not its beginning.
- The row above the prompt says what it waits for: a review, an agent, a hook, a summary or the model.

### Fixed

- `/review` starts a review on the screen too. It opened `/diff`, also for those with a skill of that name.
- `ctrl+o` shows all that a command or a server's tool printed, read from its file. What isn't kept any more is named at its place, with how many lines it is.
- The time of a turn doesn't count how long a question waited for you.
- What you stop says "stopped after 4.3s", whoever began it. It isn't red and doesn't say "failed".
