# Edge cases of `store`

How to read this list: [edge-cases.md](../edge-cases.md).

## What agents hand back

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| AGENT-064 | The agent's changed files get the wrong owner in the diff | Agents A and B write to the same checkout at the same time; open the diff of A | Each change is listed under the agent whose tool made it; changes by commands are marked "changed while A's command ran" | wrong result, sometimes | [claude-code#97146](https://github.com/anthropics/claude-code/issues/97146) |

## Stopping

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| AGENT-090 | Two programs both stop and continue the same agent | Program 1 stops agent A while program 2, attached to the same session, sends it a message | One order wins and both screens show the same state within 1 s | wrong result, rare | ours |

## The parent moves on while agents run

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| AGENT-092 | Going back to a point before the agents started | Prompt 3 starts 2 agents; go back to before prompt 3 while they run | The person is told that 2 agents run from the removed part and chooses to stop or keep; results of removed agents never enter the new conversation | wrong result, common | [claude-code#100973](https://github.com/anthropics/claude-code/issues/100973) |
| AGENT-093 | Going back also undoes files that an agent is writing now | Agent is changing `a.rs`; go back with files | The agents are stopped first; files end as they were at that point; no write comes after | loses data, sometimes | ours |
| AGENT-094 | Going back leaves out files changed by agents | Agent changed 5 files in the same folder; go back to before it started, with files | All 5 are restored, or the ones that can't be are named before the person confirms | loses data, common | [claude-code#115347](https://github.com/anthropics/claude-code/issues/115347) |
| AGENT-096 | Each fork copies the whole history and old pictures to disk | Session with 300 MB of history and 50 screenshots; start 100 agents with a copy of the conversation; measure disk use | Forks point to the shared history; growth is under 1 MB for each agent before its own work | crash or hang, sometimes | [codex#34268](https://github.com/openai/codex/issues/34268) |
| AGENT-101 | A second program takes over agents that the first one still runs | Program 1 runs 3 agents; start program 2 on the same session | Program 2 sees a live owner (process id and its start time) and only watches, or asks; no agent runs twice | money, sometimes | [opencode#51213](https://github.com/anomalyco/opencode/issues/51213) |

## To-do lists

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| AGENT-259 | Going back does not take the list back | Mark item 3 done, go back to before that prompt | The list is the one of that moment | wrong result, sometimes | ours |

## Goals that run for hours

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| AGENT-278 | The disk fills up in hour 5 | Data folder has 1 MB left during a goal run | Pauses with "disk full" before anything is lost; goes on once there is room; the history can be read | loses data, sometimes | ours |

## Pictures

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| AGENT-427 | A picture lies three times in the session file | Paste a 5 MB picture; size of the session's files after 20 turns, a fork and a resume | Stored once by content, under 1.1 times its size | crash or hang, sometimes | [claude-code#120282](https://github.com/anthropics/claude-code/issues/120282) |

## Monorepos and shared computers

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| AGENT-478 | Two people on one server | Same project in `/srv/p`, two users, also with umask 077 and 002; temporary folder `/tmp/blink` made by the first | Each has own temporary folder with mode 700, not one with a name that can be guessed and taken; sessions can't be read by the other | security, sometimes | ours |
| AGENT-479 | One home folder on two computers | Network home used on hosts A and B; both have pid 4000 in a lock file | The lock has host, pid and start time; B doesn't take A's lock as dead | loses data, rare | ours |
| AGENT-480 | Files that sync services move away | Project in iCloud or OneDrive with files that are only online | Reading loads them or says "only online"; a file isn't taken as empty and overwritten | loses data, sometimes | [claude-code#62140](https://github.com/anthropics/claude-code/issues/62140) |

## Records for the company

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| AGENT-487 | Old sessions are deleted without anyone asking | Clean-up age 30 days; set the clock wrong by a year; start | Nothing is deleted because of a jump of the clock; the age is a setting and is shown | loses data, sometimes | [claude-code#109897](https://github.com/anthropics/claude-code/issues/109897) |

## Combinations

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| MODEL-322 | Two windows continue one session | Both send a message at once and both stream | The second is refused or gets a fork; calls and results of the two are never mixed in one history | loses data, sometimes | ours |
| MODEL-325 | A broken disk meets a paid answer | ENOSPC when the finished $2 answer is saved | The answer stays on screen and in memory, the person is told; the next paid call is not made until saving works or they agree | loses data, rare | ours |

## Injection

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| SAFE-141 | Session file secret | Run a command with `TOKEN=secret`, restart, inspect session storage. | Session persistence redacts secret values while retaining safe structure. | security, common | [csrc.nist.gov](https://csrc.nist.gov/pubs/sp/800/57/pt1/r5/final) |
| SAFE-142 | Public page transcript | Enable share/export on a session containing a secret output. | Public export excludes secret-bearing tool input and output by default. | security, common | [csrc.nist.gov](https://csrc.nist.gov/pubs/sp/800/122/final) |

## Crash durability

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| STATE-001 | A crash after appending bytes but before the newline leaves a valid prior session prefix | Start a turn, kill -9 while the final JSON object is being written, then resume | The reader ignores only the incomplete tail after validating the last complete line and reports recovery | loses data, common | [codex#28224](https://github.com/openai/codex/issues/28224) |
| STATE-002 | A crash after replacing the session file but before replacing its index hides a saved session | Save a session, kill the process between rename of the log and index update, reopen the picker | The session is discoverable by scanning or a journal repair rebuilds the index | loses data, sometimes | [pubs.opengroup.org](https://pubs.opengroup.org/onlinepubs/9699919799/functions/rename.html) |

## Session navigation

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| STATE-003 | Undo must restore the previous conversation and files after a command changed both | Run a file edit, invoke undo, restart, inspect the file and transcript | Both the file bytes and the corresponding conversation point return to the same checkpoint | loses data, common | [codex#9203](https://github.com/openai/codex/issues/9203) |

## Stream durability

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| STATE-006 | A long SQLite feedback log can consume hundreds of terabytes through a write loop | Run 24 hours of rapid deltas with a simulated retry loop and inspect the file size | Deduplicated checkpoints and bounded logs keep storage within the documented limit | money, sometimes | [codex#28224](https://github.com/openai/codex/issues/28224) |

## Append

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| STATE-007 | Two events receive the same sequence after two writers race | Open the same session from two processes and append one event each at the same instant | The lock or allocator gives unique monotonic sequence numbers and both events remain | loses data, common | [pubs.opengroup.org](https://pubs.opengroup.org/onlinepubs/9699919799/functions/fcntl.html) |
| STATE-008 | A writer truncates a complete event when replacing a line in place | Force a checkpoint update while another process reads the same log | Writers append immutable lines and never edit a committed line | loses data, sometimes | ours |
| STATE-009 | An fsync failure is reported as success | Mount the session directory on a filesystem that returns EIO from fsync | The save fails visibly and the prior durable checkpoint remains resumable | loses data, rare | [pubs.opengroup.org](https://pubs.opengroup.org/onlinepubs/9699919799/functions/fsync.html) |
| STATE-010 | Directory metadata is not synced after a rename | Write a temp log, rename it, pull power before syncing the parent directory | The recovery protocol syncs the directory or marks the save uncertain without deleting the old log | loses data, rare | [pubs.opengroup.org](https://pubs.opengroup.org/onlinepubs/9699919799/functions/fsync.html) |
| STATE-011 | A temp file is left as the selected log after a crash | Kill during temp-file write before rename, then open the session | The loader chooses only a committed filename and cleans or quarantines orphan temps | wrong result, sometimes | [pubs.opengroup.org](https://pubs.opengroup.org/onlinepubs/9699919799/functions/rename.html) |
| STATE-012 | A zero-byte temp file shadows a valid log | Create session.tmp at the same time as session.jsonl and reopen | The valid committed log wins and the temp file is ignored | loses data, rare | ours |
| STATE-013 | Two processes both believe they own an exclusive lock | Start two agents on an NFS home where advisory locks are unreliable | The implementation detects unsupported locking and prevents concurrent writes or uses a safe lock service | loses data, rare | [man7.org](https://man7.org/linux/man-pages/man2/flock.2.html) |
| STATE-014 | A stale lock from a killed process blocks every future open | Kill the owner while its lock file remains, then launch a new process | The new process can recover ownership after checking the recorded PID and host | crash or hang, common | ours |
| STATE-015 | A lock file is reused by another host with the same PID | Copy a session directory between hosts and start PID 1234 on both | Lock identity includes a host or boot identifier and never treats the remote owner as alive | loses data, rare | ours |
| STATE-016 | The sequence counter wraps at u64::MAX | Seed seq=u64::MAX and append one event | The append fails safely with a clear error and preserves the last event | wrong result, rare | ours |
| STATE-017 | A duplicate event is replayed after retrying an acknowledged write | Return a timeout after the server persisted seq 9, then retry the same event | The event has an idempotency key or duplicate detection so replay does not run the tool twice | loses data, sometimes | ours |
| STATE-018 | The last line has a valid prefix and invalid UTF-8 continuation | Write bytes ending in 0xE2 0x82 without a final byte and resume | The corrupt tail is quarantined and earlier UTF-8 events replay exactly | loses data, rare | [rfc-editor.org](https://www.rfc-editor.org/rfc/rfc3629) |
| STATE-019 | A newline inside a JSON string is written as a literal line break | Save text containing byte 0x0A without JSON escaping | The serializer escapes it and the loader never splits one event into two | loses data, common | ours |
| STATE-020 | CRLF conversion changes hashes of event lines | Save on Windows, copy to Linux, and verify the event chain | Line endings are canonical and integrity checks remain valid across platforms | wrong result, sometimes | ours |
| STATE-021 | A BOM before the first JSON object makes strict parsing fail | Prefix the log with UTF-8 BOM bytes EF BB BF | The reader accepts or strips one BOM and does not lose the first event | crash or hang, sometimes | ours |
| STATE-022 | A log line exceeds the parser allocation limit | Append one 10 MB text part as a single event | The loader streams or applies a documented limit with a recoverable error, never panics or hangs | crash or hang, common | ours |
| STATE-023 | One 1 GB tool output is read fully into RAM during resume | Record a 1 GB result and reopen the session | The index stores offsets and the UI loads only the visible slice | crash or hang, sometimes | ours |
| STATE-024 | A FIFO placed in the session directory blocks discovery | Create a named pipe with a session-like filename and open the picker | Discovery ignores non-regular files and never opens the FIFO | crash or hang, rare | [pubs.opengroup.org](https://pubs.opengroup.org/onlinepubs/9699919799/functions/stat.html) |
| STATE-025 | A device node is read as a session file | Create a character device entry where a log is expected and scan | The scanner checks file type and skips devices | security, rare | ours |
| STATE-026 | A symlink swaps a temp path to a sensitive file between checks | Replace session.tmp with a symlink to ~/.ssh/known_hosts during save | The save uses no-follow or directory handles and cannot overwrite the target | security, sometimes | [man7.org](https://man7.org/linux/man-pages/man2/openat.2.html) |

## Sessions

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| STATE-027 | A picker reads all 50,000 session files before drawing | Create 50,000 saved sessions and open the picker on a 20-column terminal | The first frame appears within 50 ms and search uses an index or bounded batches | crash or hang, common | ours |
| STATE-028 | A corrupted session prevents every other session from appearing | Put invalid JSON in session 100 of 1,000 and open the picker | The bad entry is marked corrupt while the remaining sessions remain searchable | wrong result, common | ours |
| STATE-029 | A session filename contains a slash-like Unicode character that collides in display | Create names using U+2215 and ASCII slash | Storage uses an opaque ID and displays the exact name with an unambiguous escape | wrong result, sometimes | [unicode.org](https://unicode.org/reports/tr36/) |
| STATE-030 | Renaming a session loses its history when the process crashes mid-rename | Rename old to new and kill after the directory rename but before metadata update | Either old or new opens the same history and repair completes the metadata | loses data, common | [pubs.opengroup.org](https://pubs.opengroup.org/onlinepubs/9699919799/functions/rename.html) |
| STATE-031 | Two sessions with the same human title are merged | Create two sessions named "bug" in different projects | The picker keys by immutable session ID and shows both records | loses data, common | ours |
| STATE-032 | Deleting a session removes a different session after index compaction | Delete item 10 while item 11 is selected and restart | The selected immutable ID is deleted and no neighboring session changes | loses data, sometimes | ours |
| STATE-033 | A delete crash leaves an index entry pointing at a missing log | Kill after unlinking the log and before index commit | The picker removes or marks the stale entry and never opens a different log | wrong result, common | [pubs.opengroup.org](https://pubs.opengroup.org/onlinepubs/9699919799/functions/rename.html) |
| STATE-034 | A deleted session remains in full-text search cache | Delete a session containing a secret token, then search that token | Search returns no deleted content and cache files are purged or encrypted | security, common | ours |
| STATE-035 | Export follows a session symlink outside the project | Point an export path at /etc/passwd through a symlink | Export refuses symlink traversal unless the destination was explicitly approved | security, sometimes | [man7.org](https://man7.org/linux/man-pages/man2/openat.2.html) |
| STATE-036 | Export silently drops tool images and opaque reasoning | Export a session containing image parts and provider opaque values | The export preserves every typed part or clearly labels an intentionally omitted private value | wrong result, common | ours |
| STATE-037 | Import accepts a session from a newer schema and misreads events | Import a file with schema version 99 and a changed field type | The importer refuses with a version message and keeps the original session intact | wrong result, common | ours |
| STATE-038 | Import treats an older missing field as a false value | Import a version 1 event without permission_mode | The migration supplies the documented default and records the migration version | wrong result, common | ours |
| STATE-039 | A fork shares mutable event storage with its parent | Fork at event 8, append event 9 only in the child, then reopen parent | Parent history is unchanged and child has a distinct immutable lineage | loses data, common | ours |
| STATE-040 | Forking at a live partial turn includes uncommitted deltas | Fork while text deltas stream before MessageAdded | The fork starts at the last durable event and labels the partial turn interrupted | wrong result, sometimes | ours |
| STATE-041 | Resume after a moved project path executes tools in the old directory | Move /work/app to /work/app-renamed and resume its session | The session records the new canonical cwd and requires confirmation before a changed root runs tools | security, common | ours |
| STATE-042 | Resume after a project is renamed to a different repository opens by basename | Move project A to a folder named project B while project B already has sessions | The match uses canonical identity such as repository root or explicit selection, never basename alone | security, sometimes | ours |
| STATE-043 | Clock rollback makes a new session sort before all old sessions | Set system time back 24 hours and save a new session | Ordering uses monotonic IDs or tie-breakers and retains creation ordering | wrong result, sometimes | [rfc-editor.org](https://www.rfc-editor.org/rfc/rfc3339) |
| STATE-044 | Clock jump forward overflows a millisecond timestamp | Set time to year 10000 before writing an event | The timestamp is range-checked and save continues with a safe representation or clear error | crash or hang, rare | [rfc-editor.org](https://www.rfc-editor.org/rfc/rfc3339) |
| STATE-045 | A leap-second timestamp cannot be parsed by a strict reader | Write 2016-12-31T23:59:60Z in metadata | The reader accepts the declared timestamp policy and does not discard the session | wrong result, rare | [rfc-editor.org](https://www.rfc-editor.org/rfc/rfc3339) |
| STATE-046 | A session ID collision after reinstall opens another user’s transcript | Reset the random source to the same seed across two homes | IDs are cryptographically unique within the storage namespace and collision recovery refuses overwrite | security, rare | ours |
| STATE-047 | A program opens a session while another program truncates it | Run a compaction writer concurrently with a resume reader | Readers see an old complete generation or a new complete generation, never a mixed file | loses data, sometimes | ours |
| STATE-048 | Half-written last line is silently accepted as a complete assistant message | Cut a MessageAdded JSON object after the `text` field and add a newline | The loader validates the full object and marks the turn interrupted instead of inventing content | wrong result, common | ours |
| STATE-049 | A corrupt middle line causes later valid events to be replayed out of order | Replace line 5 with `{bad` while lines 6-10 remain valid | The reader reports the gap and refuses unsafe replay or uses a chain to prove later lines belong | wrong result, sometimes | ours |
| STATE-050 | A hash chain uses local time and differs after timezone migration | Copy a session from PST to UTC and verify checksums | Integrity data uses canonical bytes and UTC or no wall clock in the hash | wrong result, sometimes | [rfc-editor.org](https://www.rfc-editor.org/rfc/rfc3339) |
| STATE-051 | Search matches hidden reasoning that the user cannot see | Index a secret in Reasoning and search for it in the visible transcript | Search follows the documented visibility rule and does not reveal hidden content accidentally | security, sometimes | ours |
| STATE-052 | Search parser treats a query beginning with a dash as an option | Search for `--delete` in a session | The query is data, not a command flag, and returns matching text | wrong result, common | ours |
| STATE-053 | Search regex causes catastrophic backtracking on 1 MB input | Search 1 MB of `a` with `(a+)+$` | The search has a time or regex complexity limit and remains cancellable | crash or hang, sometimes | ours |
| STATE-054 | Search on invalid UTF-8 panics in a text index | Index a session whose external file name contains invalid bytes | The index stores bytes safely or skips the name with a visible diagnostic | crash or hang, rare | [rfc-editor.org](https://www.rfc-editor.org/rfc/rfc3629) |

## Checkpoints

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| STATE-055 | Rewind conversation only leaves file edits from later turns active | Make a file edit, rewind with conversation=true and files=false, resume | The transcript and file state follow the selected flags exactly and disclose the mismatch | wrong result, common | ours |
| STATE-056 | Rewind files only changes the file while the model still sees later messages | Make a file edit, rewind with files=true and conversation=false | The engine records the mixed state explicitly and does not silently claim a coherent earlier turn | wrong result, sometimes | ours |
| STATE-057 | Rewind to a nonexistent event number deletes current work | Request to_event=999999 in a 10-event session | The command fails without changing files or conversation | loses data, common | ours |
| STATE-058 | Rewind to event zero removes the session header | Rewind a session to 0 and restart | The session header remains and the resulting empty conversation is valid | crash or hang, common | ours |
| STATE-059 | A checkpoint captures files while one file is still being written | Interrupt a 100 MB write at 50 MB, then create a checkpoint | The checkpoint marks the file incomplete or stores a consistent pre-write version | loses data, sometimes | ours |
| STATE-060 | A hard link causes a checkpoint restore to mutate another path | Create hard links a and b to the same inode, edit a, restore a | Restore preserves the intended inode relationship or warns before changing b | loses data, rare | [man7.org](https://man7.org/linux/man-pages/man2/link.2.html) |
| STATE-061 | A symlink target changes after snapshot enumeration | Enumerate symlink file, swap target, then read it for checkpoint | Snapshot uses stable handles or refuses changing symlinks and never captures an unintended secret | security, sometimes | [man7.org](https://man7.org/linux/man-pages/man2/openat.2.html) |
| STATE-062 | File mode bits are lost on restore | Checkpoint an executable 0755 file and restore it | Contents, mode, ownership policy, and executable bit follow the documented restore contract | wrong result, common | ours |
| STATE-063 | Setuid bits survive restore into an untrusted directory | Checkpoint a setuid file and restore as an unprivileged user | Restore strips dangerous privilege bits unless explicitly supported and authorized | security, rare | ours |
| STATE-064 | A deleted directory is recreated with the wrong case on a case-insensitive disk | Delete `Readme` then restore `README` on APFS case-insensitive volume | The restore detects the collision and preserves the exact intended path without overwriting another file | loses data, sometimes | [unicode.org](https://unicode.org/reports/tr15/) |
| STATE-065 | Two Unicode-normalised filenames collapse into one snapshot entry | Create NFC `café` and NFD `café` on a filesystem that treats them equal | The snapshot records the filesystem identity and refuses silent merge or loss | loses data, sometimes | [unicode.org](https://unicode.org/reports/tr15/) |
| STATE-066 | A filename differs only by trailing dot on Windows | Create `notes` and `notes.` in a portable checkpoint | The format detects Windows-equivalent names and reports a collision before restore | loses data, sometimes | [learn.microsoft.com](https://learn.microsoft.com/en-us/windows/win32/fileio/naming-a-file) |
| STATE-067 | A Windows reserved name cannot be restored | Checkpoint `CON`, `NUL`, and `COM1.txt` on Linux, restore on Windows | The restore rejects or safely remaps reserved names with a reversible manifest | loses data, common | [learn.microsoft.com](https://learn.microsoft.com/en-us/windows/win32/fileio/naming-a-file) |
| STATE-068 | A path longer than the platform limit is truncated into another file | Checkpoint a 5000-byte relative path and restore on Windows | The path is rejected with its full name and no prefix is written | loses data, sometimes | [learn.microsoft.com](https://learn.microsoft.com/en-us/windows/win32/fileio/naming-a-file) |
| STATE-069 | A file changes between hashing and copying | Modify a 2 GB file after its hash is computed but before copy completes | The snapshot retries or reports a changed-file conflict and never labels the wrong bytes as saved | loses data, common | ours |
| STATE-070 | A binary file is decoded as text and rewritten | Checkpoint a PNG containing NUL and invalid UTF-8, restore it | Binary bytes and mode remain byte-for-byte identical | loses data, common | ours |
| STATE-071 | A sparse file becomes a fully allocated file | Checkpoint a 1 TB sparse file with one 4 KB block, restore it | Sparse extents are preserved or the operation refuses before exhausting the disk | money, sometimes | ours |
| STATE-072 | An xattr or resource fork is dropped from a macOS file | Checkpoint a file with com.apple quarantine and a resource fork | The documented metadata is preserved or the user sees an explicit loss warning | wrong result, sometimes | ours |
| STATE-073 | A submodule directory is copied as ordinary files | Checkpoint a repository containing a gitlink submodule | The checkpoint preserves the gitlink and submodule boundary without recursively capturing unrelated history | wrong result, common | [git-scm.com](https://git-scm.com/docs/gitrevisions) |
| STATE-074 | An ignored file is restored despite a project ignore rule | Checkpoint with a secret in `.env` ignored by git, restore into a clean tree | The agent follows its explicit checkpoint policy and never silently exposes ignored secrets in a transcript or export | security, common | ours |
| STATE-075 | Line-ending conversion changes an edit patch | Edit CRLF file, checkpoint, restore on Linux | The checkpoint preserves original bytes and line-ending style | loses data, common | [git-scm.com](https://git-scm.com/docs/gitattributes) |
| STATE-076 | A UTF-16 file is converted to UTF-8 without notice | Checkpoint a UTF-16LE file with BOM and restore it | Encoding and BOM survive, or a visible conversion record allows exact recovery | loses data, sometimes | ours |
| STATE-077 | A file with an embedded NUL is truncated by a C-string API | Edit bytes `61 00 62` and checkpoint | The snapshot length comes from file metadata and includes all bytes | loses data, common | ours |
| STATE-078 | A million-file checkpoint spends hours before recording anything | Create 1,000,000 tiny files and start checkpoint | The checkpoint streams progress, can resume, and never blocks the UI indefinitely | crash or hang, sometimes | ours |

## Git

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| STATE-080 | A worktree session resolves to the main repository root | Create two worktrees and resume from the second path | The cwd and git metadata identify the selected worktree, not the common git dir | wrong result, common | [git-scm.com](https://git-scm.com/docs/git-worktree) |
| STATE-082 | A branch is force-reset after a checkpoint | Save at commit A, reset branch to B, then rewind | The checkpoint uses its own file snapshot or clearly reports commit divergence | loses data, sometimes | [git-scm.com](https://git-scm.com/docs/gitrevisions) |
| STATE-085 | A malicious hook runs during checkpoint restore | Put a hook that writes a secret during a restore operation | Restore does not invoke hooks unless the explicit git command was approved | security, sometimes | [git-scm.com](https://git-scm.com/docs/gitrevisions) |
| STATE-086 | LFS pointer text is snapshotted instead of the large object | Use a tracked LFS file with a pointer and missing smudge object | The session records pointer versus hydrated content accurately and reports missing LFS data | wrong result, sometimes | [git-lfs.com](https://git-lfs.com/) |
| STATE-087 | A git-ignored directory contains a nested repository | Create ignored/vendor/.git and run repository discovery | Discovery stops at the intended repository boundary and does not read nested untrusted state | security, sometimes | [git-scm.com](https://git-scm.com/docs/gitrevisions) |
| STATE-088 | A bare repository has no working tree | Start from a bare repo path and request a file edit | The agent reports no working tree and does not write into object storage | wrong result, rare | [git-scm.com](https://git-scm.com/docs/gitrevisions) |

## Installation

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| STATE-130 | An update changes the schema before all old sessions migrate | Install a version with a new event schema and open old logs | Migration is staged per session with rollback and old sessions remain readable | loses data, common | ours |
| STATE-133 | Two versions concurrently migrate the same home | Launch v1 and v2 against one home simultaneously | A migration lock or compatibility layer prevents mixed-schema writes | loses data, rare | [pubs.opengroup.org](https://pubs.opengroup.org/onlinepubs/9699919799/functions/fcntl.html) |

## Storage

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| STATE-139 | The home filesystem is full halfway through a checkpoint | Fill the volume until write returns ENOSPC during a 100 MB save | The old checkpoint remains valid, the partial file is quarantined, and the error names disk-full | loses data, common | [man7.org](https://man7.org/linux/man-pages/man2/write.2.html) |
| STATE-140 | The quota is exhausted despite free disk space | Apply a per-user quota below the session size and save | The save handles EDQUOT exactly like a recoverable durability failure | loses data, sometimes | [man7.org](https://man7.org/linux/man-pages/man2/write.2.html) |
| STATE-141 | The home becomes read-only after the session starts | Remount or simulate EROFS on the next append | The agent continues read-only, preserves memory for export, and never loops on writes | crash or hang, sometimes | [man7.org](https://man7.org/linux/man-pages/man2/write.2.html) |
| STATE-142 | A network home returns ESTALE after a directory rename | Place sessions on NFS and rename the parent while saving | The agent retries safely or reports stale state without overwriting a new session | loses data, rare | ours |
| STATE-143 | A synced folder creates conflict copies of one session log | Let a sync service create `session (conflicted copy).jsonl` | The picker treats conflict copies as untrusted duplicates and asks for a deterministic merge | loses data, sometimes | ours |
| STATE-144 | A cloud sync exposes plaintext session files to another device | Sync a session containing an API key to a second account | Sessions are encrypted at rest or secrets are excluded and redacted before sync | security, sometimes | ours |
| STATE-145 | Filesystem case folding makes two session IDs collide | Use IDs differing only by case on a case-insensitive volume | The storage encoding avoids collisions and detects preexisting duplicates | loses data, common | ours |
| STATE-146 | Filesystem Unicode normalization makes two IDs collide | Use NFC and NFD IDs on macOS | The storage key is normalized or escaped with collision detection | loses data, common | [unicode.org](https://unicode.org/reports/tr15/) |
| STATE-147 | A path component is 255 bytes but 255 Unicode characters | Create a multibyte filename at the component limit | The implementation measures filesystem bytes and reports a precise limit failure | crash or hang, sometimes | ours |
| STATE-148 | A session directory has permissions 0777 after creation | Set umask 000 and create a new session | The directory and files use restrictive modes independent of umask | security, common | ours |
| STATE-149 | A preexisting session file is world-readable | Create a session with mode 0644 and reopen | The program refuses or repairs unsafe permissions before writing secrets | security, common | ours |

## Process lifecycle

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| STATE-156 | Two programs attach to one session and both answer the same question | Open the same session in two terminals and submit answers concurrently | Only one answer is accepted and the other UI receives the resolved event | wrong result, common | ours |
| STATE-158 | A parent exits while a child agent still writes the session | Start a subagent, kill the parent, leave child alive | The child is reparented or stopped without corrupting the shared log | loses data, sometimes | ours |
| STATE-159 | A process inherits a session lock across exec | Acquire lock, exec a helper, close the original descriptor incorrectly | Lock lifetime follows the owning process and does not deadlock future opens | crash or hang, rare | [pubs.opengroup.org](https://pubs.opengroup.org/onlinepubs/9699919799/functions/fcntl.html) |

## Containers

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| STATE-160 | A container maps the same home to two paths | Mount /home and a bind alias, then start two agents | Canonical identity prevents duplicate writers through aliases | loses data, sometimes | ours |
| STATE-161 | The container clock differs from the host clock | Run a container with a skewed clock and append events | Ordering and IDs remain valid without trusting container wall time | wrong result, sometimes | [rfc-editor.org](https://www.rfc-editor.org/rfc/rfc3339) |
| STATE-162 | A root process inside a container changes ownership of the host session | Run a tool as uid 0 against a bind-mounted session directory | The sandbox denies ownership changes or the writer detects and repairs unsafe modes | security, rare | ours |
| STATE-163 | A read-only bind mount causes a busy retry loop | Mount the state path read-only and start a turn | The program switches to read-only mode after one clear failure | crash or hang, common | ours |

## State indexing

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| STATE-167 | The index points to an offset in the middle of a UTF-8 code point | Build an offset index over multibyte text and seek to a character | Offsets are byte offsets validated at event boundaries and never return malformed text | wrong result, sometimes | [rfc-editor.org](https://www.rfc-editor.org/rfc/rfc3629) |
| STATE-168 | An index built before compaction points at old offsets | Compact a log then search using the old index | The generation number invalidates stale offsets and search rebuilds only the affected index | wrong result, common | ours |
| STATE-169 | An index update is durable before the corresponding event | Kill after index write but before event append | The index is rebuilt from the authoritative event log and never invents an event | wrong result, sometimes | ours |
| STATE-172 | A progress cursor stores only the last visible screen and loses transcript data | Resize while 10,000 events stream, then resume | The durable event log remains complete independent of terminal rendering | loses data, common | ours |
| STATE-175 | A compacted session cannot be rewound before the summary boundary | Compact events 1-500 then request rewind to event 100 | The system keeps a durable checkpoint or clearly refuses with the earliest rewind event | wrong result, common | ours |
| STATE-176 | A fork after compaction references deleted parent segments | Fork from a compacted event and delete the parent cache | The child owns or references durable segments that remain available | loses data, sometimes | ours |
| STATE-177 | A 50,000-session picker allocates every full transcript | Populate 50,000 sessions with 100 KB each and open the picker | The picker reads metadata and a bounded result set only, within memory target | crash or hang, common | ours |
| STATE-178 | A 100,000-event session scrolls by decoding every hidden event | Open the end of a session with 100,000 events | Only visible ranges are decoded and keypress latency stays within 16 ms | crash or hang, common | ours |
| STATE-179 | A million-file repository blocks session resume on recursive scan | Resume from a repository containing 1,000,000 files | Resume uses saved project identity and ignores unrelated files until requested | crash or hang, common | ours |
| STATE-180 | An event with an unknown type makes all later events invisible | Insert `type:"future_event"` between known events | The reader preserves unknown events as opaque records and replays later known events safely | wrong result, common | ours |
| STATE-181 | An event with duplicate fields is parsed differently by indexer and replay | Insert duplicate `seq` fields with different values | All readers reject or canonicalize duplicates identically | wrong result, sometimes | [rfc-editor.org](https://www.rfc-editor.org/rfc/rfc8259) |
| STATE-182 | A JSON number beyond u64 becomes a rounded float | Write seq=18446744073709551616 | The parser rejects out-of-range integers and never silently rounds the sequence | wrong result, common | [rfc-editor.org](https://www.rfc-editor.org/rfc/rfc8259) |
| STATE-183 | A NaN cost value breaks JSON export | Record cost usd=NaN through a provider adapter | The value is rejected or encoded by an explicit policy and export stays valid JSON | wrong result, sometimes | [rfc-editor.org](https://www.rfc-editor.org/rfc/rfc8259) |
| STATE-184 | A negative token count wraps into a huge unsigned number | Import usage input=-1 | Validation rejects the value before arithmetic or storage | money, common | ours |
| STATE-189 | A user answer is saved without its request ID | Answer two simultaneous questions with the same text | Each answer attaches to the correct immutable request ID | wrong result, common | ours |
| STATE-191 | A session copied while open contains a mix of old and new generations | Copy the directory during an append and open the copy | The copy opens as the last complete generation or is marked incomplete | loses data, common | ours |
| STATE-192 | A network share disconnects after the model response but before save | Drop the mount after receiving the final message | The response stays in memory for export or retry and the user gets a clear unsaved-state notice | loses data, sometimes | ours |
| STATE-193 | A read-only home prevents writing crash diagnostics and hides the original error | Make all state paths read-only and trigger a parse failure | The error is emitted to stderr or the UI without requiring another state write | confusing, common | ours |
| STATE-194 | A session file is replaced by a directory after discovery | Discover session.jsonl, replace it with a directory, then open | The open rechecks file type and reports a race rather than traversing it | security, rare | ours |
| STATE-195 | A path contains an unpaired surrogate from a Windows API | Return a filename with invalid UTF-16 conversion | The path is represented losslessly or skipped without panic or data loss | crash or hang, rare | [learn.microsoft.com](https://learn.microsoft.com/en-us/windows/win32/fileio/naming-a-file) |

## Rewind durability

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| STATE-196 | A rewind implementation restores chat context but leaves the agent-edited files at the newer state | Make a code edit, invoke rewind to an earlier prompt, restart, and compare both transcript and file bytes | The rewind commits one checkpoint for conversation and files or reports the two requested scopes explicitly | loses data, common | [codex#11626](https://github.com/openai/codex/issues/11626) |

## Session export

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| STATE-197 | A user cannot export the conversation history from a long-running session | Create 10,000 events, request export, and interrupt during output | Export streams from durable offsets, resumes after interruption, and preserves all recorded events | loses data, common | [gemini-cli#2554](https://github.com/google-gemini/gemini-cli/issues/2554) |

## Remote state

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| STATE-198 | A session tied to one machine cannot resume after remote development changes the host path | Start on host A, copy the project and session to host B with a different home and resume over SSH | The session separates project identity from host-specific paths and asks only for paths that need remapping | wrong result, common | [codex#10450](https://github.com/openai/codex/issues/10450) |

## Undo durability

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| STATE-205 | An undo feature restores a screen snapshot but not the underlying file checkpoint | Edit two files, invoke undo, then reopen from a fresh process | Undo restores the durable file generation and transcript boundary, not only rendered text | loses data, common | [crush#1300](https://github.com/charmbracelet/crush/issues/1300) |
