# Features of `store`

How to read this list: [parity.md](../parity.md).

## Sessions

| ID | What a person can do or notice | What a test must see | Tier | Sources |
|---|---|---|---|---|
| F-0492 | Everything is saved as it happens, in a file you can read | After the program is killed in the middle of a turn, every finished message and call is there | core | CC-731 CC-1166 CC-1293 CX-197 OC-120 |
| F-0493 | Go on with the last session of this folder with `--continue` | Of two sessions the second one's history is in the request; sessions of scripts don't count | core | CC-005 OC-002 |
| F-0494 | Go on with any session by its id, the start of its id, its name or its file with `--resume` | The request has the earlier messages, from another folder too; an unclear name lists the ones that fit | core | CC-006 CC-121 CC-1244 CX-022 CX-051 |
| F-0495 | Find a session with `--resume` or `/resume` by typing words from it; see its text before you open it | A word from the middle of an old session finds it, and its text is shown before it opens; folder, branch and project filters work | core | CC-183 CC-732 CX-198 OC-051 AG-032 |
| F-0496 | The picker opens at once with 50,000 sessions | It is on screen within its limit and reads no session file to get there | core | ours |
| F-0497 | A session comes back with its model, mode, goal, to-do list and folder | The next request has the model it had; mode, goal, list and folder are as before, and `bypass` isn't taken over silently | core | CC-733 |
| F-0498 | Opening a session from another folder asks where to work | The choice is kept, and commands run there | common | CX-199 |
| F-0499 | A turn that was cut off can go on by itself after a restart | With the setting on, a session that was killed goes on without a prompt, and no command runs twice | niche | CC-1097 CC-1144 CC-1245 CC-1246 CC-1247 CC-1248 |
| F-0500 | A resumed session keeps the instructions it began with, so that the cache still counts | The start of the first request after a resume equals the one before | niche | CC-053 |
| F-0501 | Give a session a name with `--name` or `/rename`; without one it gets a title | The name is in the picker and opens it; a title made by a model costs one small request | common | CC-059 CC-213 CC-734 |
| F-0502 | Work on a copy of a session with `/fork` or `--fork-session` | The copy has a new id and the whole history, and the original file is byte for byte the same | core | CC-057 CC-214 CC-735 CC-736 CX-023 AG-035 |
| F-0503 | Start again with `/clear`; the old conversation stays and can be opened | The next request has no earlier message, and the old session is in the picker | core | CC-176 CC-737 CX-100 |
| F-0504 | Hide a session from the list, or delete it with all that belongs to it | A hidden one comes back; deleting asks first and removes the files of its agents too | common | CC-752 CX-101 |
| F-0505 | Old sessions are deleted only when you set a time; notes stay | With 30 days set, one of 31 days is gone after a start and the notes are there; without it, nothing is deleted | common | CC-358 CC-748 |
| F-0506 | Save a conversation as Markdown or text with `/export` | The file has every prompt and answer, and an existing file isn't overwritten | core | CC-746 CX-106 |
| F-0507 | Export without contents or secrets, to share a problem | A key that was typed isn't in the file | common | OC-009 |
| F-0508 | Find the session that made a pull request | `--from-pr 12` opens the session that ran `gh pr create` | niche | CC-061 |
| F-0509 | A session of 100,000 events and 1 GB of output opens, scrolls and searches without a pause | Opening, one screen and one search stay under their limits, and memory too | core | ours |
| F-0510 | Two programs can't damage one session | The second one can read and copy it, and is told who has it | core | ours |
| F-0511 | A crash, a full disk or a killed terminal loses no history | Cut at any byte, the file opens with all whole lines; with a full disk the person is told and goes on after there is room | core | ours |
| F-0512 | Sessions of an older version open in a newer one | A saved session of each released format opens with the same number of turns | common | CX-040 |

## Undo

| ID | What a person can do or notice | What a test must see | Tier | Sources |
|---|---|---|---|---|
| F-0513 | Take back what the last prompt did, files and conversation, with `u` or `/undo`; `/redo` brings it back | After undo and redo, files and conversation equal the ones before, to the byte | core | CC-184 CC-407 CC-743 CC-1104 CX-201 OC-052 AG-036 |
| F-0514 | Undo also covers what commands changed, and files Git never had | `rm -rf .` with an `.env` that Git ignores: one key brings every byte and every file right back | core | CC-350 CC-745 CC-1063 OC-121 |
| F-0515 | Go back to any prompt: only files, only the conversation, or both | Each choice leaves the other part as it is; a file you changed yourself since then is named and kept | core | CC-744 CX-064 |
| F-0516 | Replace the part before or after a prompt with a summary | The files stay, and the request has the summary in place of that part | niche | ours |
| F-0517 | Undo stays fast and small in a large project | 50,000 files are covered in under 2 s where the disk can clone, and the space stays under your limit | core | ours |
| F-0518 | Try it without risk: `blinkcode dare` copies your project, lets you delete anything in the copy, and brings it back | After 60 destructive commands every covered byte is back, and the real project was never touched | core | ours |

## Taking over from another agent

| ID | What a person can do or notice | What a test must see | Tier | Sources |
|---|---|---|---|---|
| F-0519 | Open a conversation of Claude Code, Codex or OpenCode by its id or title; a plain start is always a new chat | With one of each left behind, a plain start offers nothing and sends nothing; `--resume` with its name opens it | core | ours |
| F-0520 | Nothing of another conversation is sent before you write something | It opens with an empty prompt and a line about its size; the first request is your first prompt, without keys | core | ours |
| F-0521 | A conversation that the other program is writing right now is left alone | It is neither listed nor opened, the other program is named, and nothing is changed there | core | ours |
