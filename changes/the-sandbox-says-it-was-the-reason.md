### Changed

- When a command fails because of the sandbox, the model reads that, and how the same command runs outside. Before, a script with a `git push` in it only said "unable to create temporary object directory" or "Couldn't connect to server", and the model looked for the mistake in the wrong place. On Linux the system itself says whether a command wanted to reach another computer, so a log that only speaks of it isn't taken for one.
