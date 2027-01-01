### Added

- Ask Blink Code to set itself up: "Add my model server https://llm.example.com/v1, its key is in MY_KEY", or "How do I change the mode?". It has a guide to its own settings and never sees your files: you see the lines that go and come and what they open, and after your yes the program writes only those. It never writes a key, and it checks that the server answers. `/config undo` takes the last change back. The same guide is [for you to read](https://github.com/blink-new/blinkcode/blob/main/docs/settings.md).
- `blinkcode models` names a provider of your own that has no key yet, and says what is missing. It left it out.

### Fixed

- When the key of a provider of your own is missing, the variable named is the one in your settings (`apiKeyEnv`), and no longer another one.
