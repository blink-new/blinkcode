### Added

- CLIProxyAPI and LiteLLM are found when they run on this computer: "Use my own server" has the address already, and you paste the key.
- Where a server doesn't say how much a model can read, its size is taken from the model of the same name at Blink, and shown as `about 1M`.

### Changed

- When `models` of a provider of your own names some, only these are offered. `"listModels": true` offers all others of that server, too.
- Models for pictures, sounds and videos are left out of the list of a server that says nothing but their names.

### Fixed

- `"listModels": false` no longer shows the models of an earlier answer.
- `--tools Write,Read` lets a GPT model write, too: its tool is called `apply_patch`.
