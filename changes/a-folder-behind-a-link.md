### Security

- **A folder in the sandbox settings that is a symbolic link is protected in the same way when its name ends with a slash**, as in `"unreadable": ["~/private/"]`. On macOS that protection had a gap. On Linux every command was refused.
