### Fixed

- "✓ Passed" stands only beside a command that ran a check. One that only has the word in it, such as `node -p "require('./package.json').scripts.test"`, `command -v pytest` or `./setup-test-db.sh`, no longer counts, also for a goal.
