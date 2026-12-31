### Added

- A question about a call has a third answer: no, and what to do instead, in your own words.
- `/diff turn` and `/undo` stand at the top of the window, beside what the last turn changed. A click runs them.
- After Esc the program says when agents go on in the background, and how to stop them.

### Changed

- A new look: Blink's logo at the start, one left edge for everything, a field to write in, and a green row for what was proved. It works in dark and light terminals, with 16 colors and with none.
- When a turn is over, each change is one row. `/diff turn` shows them again.
- While a question is open, everything above it is grey, and the answers are numbered at the foot of the window.
- The request that a turn began with stays in sight at the top when it has left the window.
- Lines of an answer are at most 88 wide, and code takes all there is. `screen.proseWidth` changes it.

### Fixed

- The reasons in a question that have no room end with `…` and are no longer cut without a word.
- In the list of agents, long names and paths are no longer cut where there is room.
