### Added

- After a crash or a kill, an agent that was at work is listed as cut off, and can go on with all it had read and said, under the rights that hold now.
- An agent's report says which files it changed, which it could not, and how its last command ended. That comes from what really ran, not from the agent's words.
- Whoever leaves while agents work reads how many were stopped.

### Fixed

- A prompt sent in the very moment a turn ended could be lost.
- Two agents side by side could get in each other's way when their model gave their calls the same id: a stop could reach the wrong one, and the check that a path still leads where it was allowed could be skipped.
- A tool result that a provider refuses to read no longer blocks the session: it is left out once, and the work goes on. More pictures than a provider reads make room for the newer ones.
- A tool call that the model only quotes from a file is no longer taken for one.
