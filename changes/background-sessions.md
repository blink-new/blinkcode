### Added

- `blinkcode --background "task"` goes on when you close the terminal, and `/background` does the same with the session on the screen. `blinkcode --resume <id>` looks in while it works and opens the session afterwards, `/foreground` there brings it back into the window, and `blinkcode agents stop <id>` stops it. For macOS and Linux.
- A question that was open when the program ended is asked again at the next start.

### Security

- Only you can let a command of the agent into another session, where it could answer questions in your place. No rule, no hook and no mode does.
