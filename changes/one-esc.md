### Changed

- At a question of the agent, Esc stops the work, and the next thing you write is a prompt as always. It was a "no", and the model went on and asked what you wanted instead. "No" is still there for that. A plan works the same way.

### Fixed

- Esc that closes the list behind `/` or `@` no longer counts as the first of the two that empty the prompt.
- Pressing Esc several times to stop the work no longer leads on to the earlier prompts, and keeps what you were writing.
- When you stop the work while the agent asks you something, its question goes as well. It stayed there and could still be answered, which did nothing.
