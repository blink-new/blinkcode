### Security

- **When you start in your home folder, commands change nothing there without your yes.** A command in the sandbox writes only to the temporary folders, and each other place is a question that names it. The same holds above the home folder, at the top of the disk, and in folders such as `~/.config`. A project further below works as before, and a folder that the agent makes for you there is open to its commands for that session. To have your home folder as a project, name it in your settings: `"sandbox": {"writable": ["~"]}`.

### Changed

- **With full access, a command may write to a place outside the project that it names**, such as `echo x > ~/notes.txt`. Before, it failed at first and ran a second time. What deletes a folder still needs a reason from the agent, and where your settings or your company's let nothing leave the sandbox, such a place stays closed.

### Fixed

- On Linux, a yes to a command that makes a new file outside the project now works, as in `echo x > ~/notes.txt`. Before, the file could not be made, and the agent had to ask a second time.
