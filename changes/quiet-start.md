### Changed

- The start is silent. What there is to say about your files is one line, "3 notes about your set-up · /doctor", and `/doctor` shows it. What takes away a protection still has a line of its own: a mistake in a refusal, a hook that guards and doesn't work, instructions that are too long.
- Keys that other programs have in the head of a skill, an agent or a command are no mistake any more. `blinkcode doctor` mentions them.
- What the program or a hook told the model is no line in the conversation any more. It opens with your prompt (`ctrl+o`, then `enter`).

### Added

- `/context` shows what fills the model's window, and what your own files and servers add to every request.
- `/hooks` shows which hooks run when, from which file, and what they told the model.

### Fixed

- An agent, a command or a rule in a file named `reader.md` was left out without a word, because the name is close to `README.md`.
- Started in the home folder, your own hooks, skills and servers were off, as if a project had brought them.
- While a command ran in the sandbox, a session could say that `.mcp.json` is a folder.
