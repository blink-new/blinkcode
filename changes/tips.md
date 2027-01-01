### Added

- While the agent works, a tip can stand in the empty row below, when what just happened makes one useful: a message waits for a long command, the same command was asked about three times, the conversation is nearly full. It names the key as it is set up here. At most one in a turn and three in a session, never in your very first answer, and nothing on the screen moves for it.
- A tip rests for ten sessions after you have seen it and comes three times at most. Use the key or the command it speaks of once, and it never comes again.
- Once in the life of the program, after a turn that changed files and passed its check, a tip asks whether you want to star it on GitHub.
- `/config` has a row for it, and `tips.enabled: false` switches them off. Tips of your own go into `tips.own`, those of a project into `tips.ofProject`, where they count once you trust the project.
- `spinnerTipsEnabled` and `spinnerTipsOverride` in Claude Code's settings count, with all their fields. From a project only plain texts count, and they say that they come from it.
