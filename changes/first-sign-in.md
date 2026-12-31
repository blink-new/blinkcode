### Added

- The first start has a window of its own, in the look of the rest: the three ways to a model, and below the second one the place to paste a key. A click chooses, too.
- With `--plain` the first start is said once in words, without any code for the terminal, so a screen reader can follow it.
- A long list, such as the one behind `/`, says how many more there are.

### Changed

- The first start in a session with `--inline` stands in the terminal's own scrollback and leaves nothing behind.

### Fixed

- Enter right after a pasted key no longer counts for the page that comes next, where it would have sent the key to the first provider of the list.
- Bold words can be read in terminals that have a color of their own for them.
