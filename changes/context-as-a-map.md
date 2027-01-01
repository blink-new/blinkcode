### Changed

- `/context` is a map of the window: a block of cells in the order in which the model reads them, each kind in its own color, with what is free and what is kept for the summary behind them. ↑ and ↓ or a click mark a kind and show the largest things in it, and Enter shows all of them.
- While the agent works the map fills before your eyes. Opened in the middle of a long step it has its numbers at once.
- It says what stands out: a server that takes much and wasn't used, a file that was read more than once, long instructions. `c`, pressed twice, summarizes the conversation and says before how much room that makes.

### Added

- A click on the percentage in the corner opens `/context`.

### Fixed

- After a change of model the percentage in the corner counts with the window of the new one at once. Before, it kept the old window until the next answer.
