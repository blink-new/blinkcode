### Added

- `providers.<name>.apiKeyHelper` runs a command that prints the key of a provider. It runs again when the key is older than `apiKeyHelperTtlMs`, and when the provider refuses the key.

### Security

- The command of `headersHelper` starts only after a look at the files it runs, like every other command of the settings. A script in the project that is new or changed waits for your approval.
