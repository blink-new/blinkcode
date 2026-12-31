### Fixed

- A goal counts as proved only by a check that ran after it was set or taken up again. Before, a test that had passed for an earlier goal proved the next one too.
- A goal that waited for a running turn hung when that turn was stopped or failed: it neither went on nor could be continued. It rests then, and `/goal go on` continues it.
- `/goal clear`, `/goal off`, `/goal resume` and the like stop a goal or go on with it, as in other agents. Before, each set a new goal with that word and started to work.
