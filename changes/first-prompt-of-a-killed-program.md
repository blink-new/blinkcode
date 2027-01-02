### Fixed

- After a crash on Windows, `blinkcode --continue` could go on with the session before the last one, without a word. Now it goes on with the last one, also when the program ended right after your first prompt. `/resume` and `blinkcode sessions list` show it at once, too.
