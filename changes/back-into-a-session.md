### Changed

- `blinkcode --resume` and `-c` go on with the model, thinking level and mode of that session, as `/resume` does. What you write on the command line goes before them, and full access is never taken over.
- When a session you come back to has another mode than the one you were in, one line says so.
- After you sign in elsewhere or choose another provider, the session keeps its thinking level, mode and the look of the screen.

### Fixed

- A model that a new session refuses is said once, and not at every `/clear`.
