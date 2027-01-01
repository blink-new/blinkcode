### Changed

- `blinkcode dare` compares Git's folder, too, when a command destroyed it, and counts the same files in every row. What Git did in the copy, such as a commit or a branch, is named as what undo never takes back.

### Fixed

- Up to 0.1.5, a command that writes over the files in Git's folder left branches and index broken after an undo, and `blinkcode dare` said "all as before". The commits were never touched. Undo brings all of it back now. How to repair a folder that was left broken: [docs/broken-git-folder.md](docs/broken-git-folder.md).
- A repository that a command replaced by an empty one (`rm -rf .git && git init`) comes back, too.
- An undo never brings back a repository that you took away or replaced yourself, outside the agent's commands.
- On Linux disks that make clones (Btrfs, XFS), Git's objects come back read-only, as Git makes them.
- In a narrow window the offer to go on with a session of another program wraps, and no longer cuts off why it stopped.
