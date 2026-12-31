### Added

- `/model` opens a page: context, prices and what the change costs in columns, and for the marked model who gets the conversation. `←` and `→` choose how long it thinks.
- Up to three agents stand side by side under Ctrl+T, with what each does, says and has in hand, and below them the newest of the marked one. A number opens one.

### Changed

- Models are called by their names, such as "DeepSeek V4.1 Flash", and in a narrow window without the maker.
- Code inside `${…}` in a template string has its own colors.

### Fixed

- Words that are typed while a session changes, after `/clear`, `/fork` or `/resume`, are in the prompt of the next one. On Windows they were lost, and elsewhere some of them.
- On a slow line, words typed right after opening an agent went into the prompt behind the list, where nobody saw them. A paste in the list of agents did the same.
