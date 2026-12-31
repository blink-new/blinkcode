### Added

- The first screen has the name in large letters, the model with your plan, the folder and the branch. The empty prompt suggests a question about the file that was changed last. No model is asked for that.
- The first start after an update says what is new in one line, and `/changelog` opens all of it.

### Changed

- No amounts of money on the screen, except where you have set a limit or have to decide. `/usage` has them, and `screen.cost: true` shows them all the time, as before.
- The modes have the names you know: Ask first, Accept edits, Plan mode, Auto mode, Allowed only and Full access. None of them is red. When you switch to Full access, one line says what it means.
- The last line says how full the conversation is, such as `2% context`.
- Enter in the list behind `/` completes a skill or a command that can take words, and a quiet hint says what may follow. The next Enter sends it. Commands that take nothing, such as `/usage`, run at once.
- `/help`, `/status`, `/usage`, `/context`, `/plan`, `/hooks` and `/diff` open a page of their own. Esc closes it, and nothing of it stays in the conversation.

### Fixed

- `/doctor` and the other second names of commands stand in the list, and Enter runs them. Before, Enter could take a skill in whose long name the typed letters happened to stand.
- Enter in the list takes only what was meant: a name or a word in it that begins with what you typed, or has it in one piece. Otherwise the line stays as it is, and the nearest command is named.
