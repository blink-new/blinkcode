### Fixed
- In a home folder every command took many seconds, because undo went through all files before and after it. A home folder, and any folder above one, is never gone through now: not for undo, not for the list behind `@`, not to find a similar file name. On a Mac the system no longer asks for your documents and pictures because of it.
- Nobody waits for undo any more. A command that only reads, such as `ls` or `git status`, starts at once. Any other waits 150 ms at most; when that isn't enough, `/undo` says that it doesn't cover all of what the command changed. Edits by the agent's own tools are covered as always. Only a command such as `rm -rf` waits up to 10 seconds, once, until your project is saved, and says so.
- The time of a turn no longer includes the count of its changes.
