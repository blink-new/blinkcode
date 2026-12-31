### Added

- When the agent needs a key or a password, it asks for it on a card of its own. The card shows which command gets the secret, where that command can send it, and for how long. What you type or paste there is hidden, goes to that command, and never to the model, the conversation or the history of your prompts.
- `--plain` has no hidden field, so it says no by itself and names `--secret-env`, with which you give a secret from the start.

### Fixed

- The answers of a question stay in their place after a first click. The hint "Click it once more" used to push them up, so the second click could land on another answer.
