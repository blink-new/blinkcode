### Changed

- `/model` shows a short list first: the models you used lately, then eight recommended ones with what each is good for. All others are found by typing, the best known and the newest first.
- In `/model`, tab changes how long the model thinks, and the arrow keys move in what you type.
- `/effort` lists only the levels the model of the session knows, under the same names as `/model`. Both show which one is on.

### Fixed

- A model that doesn't exist is refused at once with the nearest name, and no longer taken until the next prompt fails.
- Esc in a list such as `/model`, `/effort`, `/theme` or `/keys` leaves no command in the prompt.
- `/model` and a name typed right after the start always opens the list, and Enter waits until the models are there.
