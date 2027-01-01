### Changed

- The top of the window and `/diff` count the same: the files that this session changed and nobody has committed yet. What you or others changed beside it is named in one line below, and `c` shows all changes since the last commit, as `/diff` did before.

### Fixed

- "3 files changed" at the top no longer counts files that were different before the session began. The number also stays after `/undo` when a file is still changed.
- `/diff` stays at the top after a question or a command of your own.
- Without Git, `/diff` no longer offers the last commit and the branch.
