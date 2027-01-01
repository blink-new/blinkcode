### Fixed

- Tests that passed are shown as passed, also when the command hides their exit code, as in `npm test | tail -20` or `npm test > log; code=$?; …`. The shell says how each step ended, and the command doesn't notice. They are no longer run a second time for that.
- When a check is asked for after an answer, only what it showed is added. The answer isn't written twice.
- Where nobody can know how a check ended, the end of the turn says so without a warning.
