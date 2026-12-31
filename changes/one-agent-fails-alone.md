### Changed

- When something of ours breaks in the work of one agent, only that agent ends. The session, the other agents and your files go on, and one line says that it was our mistake. The report is in `logs/mistakes.log`.

### Security

- A hook that breaks is never taken for a yes. Before, it was skipped and the command went through.
