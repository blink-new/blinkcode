### Added

- `/skills` lists your skills and commands, and what each is for.

### Fixed

- Pasted text is put in as text, also when a picture is in the clipboard beside it. With some clipboard programs on Linux, ctrl+v took plain text for a picture it couldn't read, and nothing was pasted.
- The command names you know from Claude Code and Codex, such as `/clear`, `/permissions` or `/config`, work here or say in one line what to use.
- The list over the prompt is only as high as what is in it, counts everything it has, and says when there are no earlier sessions.
- When ctrl+p opens the commands while you are writing, the prompt says that your draft waits. Esc brings it back.
- "Enter again sends it as a message" counts only for the very next Enter.
- After an answer such as "There is no command", the next `/` begins a new line. Before, two commands could become one message to the model.
- A skill or command whose name has a space is loaded with dashes: `Our Notes` is `/Our-Notes`.
- Page up and page down work in the lists over the prompt.
