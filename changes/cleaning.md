### Added
- `sessions.keepDays` deletes sessions nobody has used for so many days. Without it, none goes. The first time, you are told at one start and they go at the next, and `blinkcode sessions undelete` brings one back for 30 days. A session with a name, one that is open and one with a planned prompt stay.

### Changed
- A session you deleted is removed for good after its 30 days.
- What is kept for undo is trimmed to its limits in every project, also in those you no longer open: 30 days and 2 GB each, or `sessions.undoMegabytes`.
