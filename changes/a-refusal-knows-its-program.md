### Fixed

- A refusal such as `Bash(rm -rf /*)`, which many people bring along from Claude Code, no longer asks about every command with a variable in it, such as `echo $TMPDIR`. It asks only where the command can still become what is refused, such as `rm $X`. The same goes for `Bash(git push:*)` and `git log $X`.
