### Fixed

- `/resume` no longer says "No earlier sessions" when it couldn't look, as when another program has the files for a moment. It tries again for two seconds, and then says that your sessions can't be read right now. `--continue` says so too, and neither begins a new session nor goes on with an earlier one in its place.
