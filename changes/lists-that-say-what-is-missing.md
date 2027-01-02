### Added

- When no session of this folder fits, `/resume` says how many there are in other folders.

### Changed

- `blinkcode sessions list` and `blinkcode agents --all` say when there are more than they show, and in JSON with `more`. `agents --all` has `--limit`, too.
- `blinkcode sessions list <words>` leaves out archived sessions, as the list without words does, and says how many of them fit. `--archived` searches those.

### Fixed

- `blinkcode sessions list <words>` with `--archived` or `--deleted` searches only there.
- `--limit 0` is refused. It showed 50.
- `blinkcode agents show --json` prints JSON.
- `/undo` and `/diff` no longer take a commit from just before the session, in the same second, for one that was made since.
