### Added

- Ctrl+Enter sends a message at once while the agent works. A command, a call of a server or an agent that runs goes on in the background, and the agent reads your words in the same turn. When it is only writing, its answer stops where it is. In terminals that don't tell Ctrl+Enter from Enter, ctrl+x ctrl+s does the same, and the hint beside your words names the key that works in yours.
- A plain Enter lets go of a command that only waits, such as `sleep`, `tail -f` or a loop that sleeps and looks. It goes on in the background two seconds later, and the agent reads your message. Tests and builds are waited for, as before.
- What you have sent and nobody has read yet can be changed. ↑ goes to it: enter edits one, delete removes it, shift+↑↓ moves it, and ctrl+enter sends it now. ctrl+y brings a removed one into the prompt, and enter puts it back in its place. The mouse does the same, and a click on the word for when changes it.
- `/new`, `/resume` and `/fork` wait for the end of the turn, in their order, in place of "Still working". Ctrl+x enter does the same for a message and for a `!` command.
- `whileWorking.enter`, also in `/config`: with `queue` Enter keeps a message for after this turn, and Tab sends it into the work.
- The names `chat:submit`, `chat:sendNow` and `chat:queueSubmit` of Claude Code's keys work.
- Enter can begin a new line when another key sends: `"enter": "new-line", "ctrl+enter": "send"`, or the same in Claude Code's own file.
- With `--plain`, `/now` and your words are read at once, and `/later` and your words after this turn.
- For programs: two new orders for `--input-format stream-json` and the app server: `read_now`, and `change_unread` with `was` and `now`, answered by the event `unread`. The event `answer_cut` says that an answer was stopped to read something. An editor that speaks ACP steers the running turn with every prompt, as before.
- Ctrl+b works for the call of a server too. It went to the background only by itself, after two minutes.

### Changed

- What waits says for what: "after npm test, 12s", "after this answer" or "after this turn".
- After Esc everything that waited stands in the prompt, in the order in which you wrote it. A part of it became a saved draft.

### Fixed

- When the window closes while a message waits, the message is there again when you open the session. It was only among the earlier prompts.
- Ctrl+b on a command no longer starts the next one of the same answer beside it, and neither does a command that goes to the background because it took too long or waits for input. The agent hears that the next one didn't run, and decides.
- A command that is queued with Tab, such as `/compact`, runs. It was sent to the model as words.
