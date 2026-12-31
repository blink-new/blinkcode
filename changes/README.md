# Lines for the changelog

A change that people notice brings its lines in a file of its own here, such as `changes/dead-sign-in.md`. Two pull requests then never meet in one place.

```markdown
### Fixed

- A sign-in that no longer works is said at the start, before you type.
```

- The sections are Security, Added, Changed, Removed and Fixed. One file can have several.
- Each line begins with `- ` and says what is different for the person who uses it.
- The name of the file is short and says what it is about. Nobody reads it afterwards.

`cargo run -p xtask -- release 0.1.3 2027-01-01` joins all files into [CHANGELOG.md](../CHANGELOG.md) and removes them. Nobody else writes there, except to correct a line.
