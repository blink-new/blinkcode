### Security

- A rule or a yes for one command no longer counts for what stands beside it in the same line. A command that can find keys, logins or what a rule refuses asks for itself, and plan mode refuses it.
- Code that names a place of keys and logins, such as `~/.ssh`, doesn't run outside the sandbox together with another command. By itself it runs in the sandbox, which keeps that place closed.
