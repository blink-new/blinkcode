### Changed

- `/hooks` shows only what hooks told the model, and no longer the text of instruction files. `/context` lists those.
- The lists in `/hooks` and `/agents` have their columns in one line, and why a hook doesn't run has the color of a warning.

### Fixed

- A project's hook for the start of a session runs with your next prompt when you trust it after the start. Before, it waited for the next session without a word.
- When a hook refuses a prompt, the reason has the color of a warning and goes away with your next prompt.
