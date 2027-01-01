### Added

- `/config` and a word finds any setting by its name or what it does, and `/config effort` says which files set it.
- `/memory` lists the instruction files and notes that are read, and opens one in your editor.
- `/init` writes a first `AGENTS.md` with the real commands of your project, or improves the one there is after you saw how.
- `/output-style` chooses how answers are written: the usual way, with explanations, or in a style of your own.
- `language` in the settings: answers, summaries and titles in your language.
- `announcements` in your company's `managed.json`: a line everybody sees at the start.

### Security

- `sandbox.readable` and `sandbox.network.unixSockets` count only from you or your company. The file of a project opens neither any more, also when you trust it.
