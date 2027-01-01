### Fixed

- When a model from `--fallback-model` or `fallbackModels` answers, its tokens and cost stand under its own name in `/usage`, `blinkcode usage --by model` and `modelUsage`, and no longer under the model that refused.
- `blinkcode doctor` and `blinkcode auth status` say that a key comes from the command in `apiKeyHelper`, and no longer that the model needs no key.
- When that command waits for your approval, the message names `/trust` and `--trust`, which exist.
- When a model of Blink answers in place of another provider's, `/usage` and `blinkcode usage` say that Blink was paid for it, and no longer the other provider.
