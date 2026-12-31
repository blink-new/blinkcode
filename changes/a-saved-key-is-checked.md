### Fixed

- `blinkcode login openai` asks the provider whether the key works before it saves it, and a key that is refused is not saved. Whoever has saved a key of a provider is set up: `blinkcode` opens with a model of that provider, and `blinkcode auth status` and `blinkcode doctor` name both.
- `blinkcode login` with the name of a provider that nobody knows says so, instead of saving a key that nothing uses.
