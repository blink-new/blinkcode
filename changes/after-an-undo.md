### Fixed

- After `/undo` the agent can make a file again that the undo took away. Before, it was told that somebody had deleted the file. When `/undo` or `/redo` put another version back, the agent is told so and reads it again.
