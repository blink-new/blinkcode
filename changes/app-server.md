### Added

- `blinkcode app-server` runs sessions for another program, such as an editor or a script: one JSON message a line on standard input and output. It opens no port, and questions go to that program.
- `blinkcode mcp serve` gives our tools for files and the web to another agent, inside your rules and hooks. It runs no commands, and what needs a yes is refused.

### Security

- What your company forbids holds during the whole session, and not only at its start: permission modes and models, also for agents that a file describes.
