### Fixed

- On a Mac with an MCP server, the first prompt could stand still for ever. A server that started at the same moment as Git held its output open. Now no program gets files or connections of another one.
- When a command for a key, for headers or for the line under the prompt leaves something running, Blink Code no longer waits for that to end.
- After you stop a prompt that hasn't reached the model yet, the next one goes out, whatever held up the first.
