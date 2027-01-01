### Added

- After an answer the empty prompt can suggest what you may want to say next, in gray. Tab or → takes it, Enter sends it then, and typing anything else makes it go away. An Enter in an empty prompt never sends it. A small model guesses it from your last three prompts and the end of the answer, and it says nothing when nothing follows.
- Your words go to nobody new: the small model is one of the same maker at the same provider. Where there is none, nothing is suggested, unless `smallModel` names one. `/config` says who reads them.
- `promptSuggestions: false`, also in `/config`, switches it off. So do `promptSuggestionEnabled` in Claude Code's settings and `CLAUDE_CODE_ENABLE_PROMPT_SUGGESTION`. After ten in a row that you didn't take it comes only now and then.
- What suggestions cost has a line of its own in the details of `/usage` and in `blinkcode usage`, and is never in the cost of a turn.
- Tab also takes the question that the prompt of a new session suggests.
- For programs: the orders `suggest_next` and `drop_suggestion`, answered by the event `suggested`. `usage_updated` has a `purpose` when a call was not for the work itself.

### Changed

- `smallModel` has an effect: it is the model for suggestions.
