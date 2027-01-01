### Changed

- `/model` shows the models you wrote into the settings for your own provider on top, under that provider's name. Typing the name finds them, and words that only stand in the middle of another name come last.
- `/model` shows prices in credits when the credits of your plan pay, and in dollars when your AI balance or your own key pays.
- When another model begins to answer, the conversation says so at that place.

### Fixed

- A model that failed at once no longer stands under "Used lately".
- After `/login` to another account, a limit in dollars no longer counts on the balance and the credits of the one before.
- A limit in dollars sets aside what a call can take from your plan credits, without the smallest amount of 0.1 credits that text no longer has. Cheap calls go on longer.
