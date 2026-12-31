### Fixed

- A failed test run stays in the row at the end of a turn unless a later one surely ran the same tests. `pytest` alone no longer takes back a failed `pytest integration/test_x.py`.
- Tests that passed before you changed something with `!`, or before the same line changed something after them, no longer count for the files as they are now.
