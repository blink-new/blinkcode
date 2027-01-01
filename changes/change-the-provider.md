### Added

- `/model openai:gpt-6.3-astra` changes the provider in the middle of a session. The conversation goes along, each key goes to its own address only, and the list has the models of every provider you have a key for.
- `modelPicker` says which models the list has, and in which order.
- `planModel` thinks in plan mode, and `model` does the work after your yes.
- `zeroRetention` sends requests only where nothing of them is kept, as far as that can be asked for: Blink and OpenRouter ask the providers behind them, and the gateway itself isn't covered. A company's `policy.zeroDataRetentionOnly` is stricter: only a model on this computer, or a provider for which the company itself sets `keepsNothing`.
- `/status` shows the proxy and the certificates, with what is wrong with them.

### Changed

- DeepSeek V4.1 Flash thinks at low effort unless you choose another. In public measurements it solves as much as at high, in less time and for less money.

### Fixed

- An open list of thinking levels loses those the model does not have as soon as they are known.
- `/theme` finds a theme of your own also when you press Enter before the files were read.
