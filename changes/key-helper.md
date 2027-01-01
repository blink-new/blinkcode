### Added

- `providers.<name>.apiKeyHelper` runs a command that prints the key of a provider. It runs again when the key is older than `apiKeyHelperTtlMs`, and when the provider refuses the key.
- `apiKeyHelper` at the top of the settings runs a command that prints the key for Blink. It counts after `BLINK_API_KEY` and before a saved sign-in.

### Changed

- After `/login` the line says who pays now: the workspace, or the saved sign-in when the workspace isn't known.
- After `/login` passed over the key in `BLINK_API_KEY`, it stays passed over when you change to another model and back.

### Security

- The command of `headersHelper` starts only after a look at the files it runs, like every other command of the settings. A script in the project that is new or changed waits for your approval.
