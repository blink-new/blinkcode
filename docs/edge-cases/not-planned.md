# Edge cases that don't apply

A case moves here, with the reason, when it can't happen in this program or asks for something we decided against.

| ID | What is unusual | Why not | What we do instead |
|---|---|---|---|
| AGENT-032 | The agent's process or task panics | Going on with the others needs unwinding, which adds 3.1 MB to every download, and no such panic was recorded up to 0.1.3 | The program gives the terminal back, says how to go on with the session, and writes a report. What was done is saved, and the agents that were cut off can be taken up again. To be looked at again when a report or an issue shows a real case |
| SAFE-107 | A permission question is left unanswered for 60 seconds | A time limit would throw away work while somebody is at lunch | The question waits as long as it takes, and nothing runs before a yes; without a person it is refused at once |
| STATE-050 | A hash chain uses local time and differs after timezone migration | Session files hold no chain of checksums over lines. Events have numbers, and long texts and saved contents carry a checksum of their own bytes | A gap in the numbers shows what is missing, and no time zone or clock is part of any check |
| STATE-066 | A filename differs only by trailing dot on Windows | What undo saves never leaves the machine and the folder it came from, so both names were there together before | A file is restored to the exact name the folder listed |
| STATE-067 | A Windows reserved name cannot be restored | What undo saves is never restored on another system | A name the system refuses is an error that names the file, and nothing else changes |
| STATE-068 | A path longer than the platform limit is truncated into another file | What undo saves is never restored on another system, and paths are never cut | A path that is too long is an error with its full name |
| STATE-158 | A parent exits while a child agent still writes the session | Agents are tasks inside one process, not processes of their own, so none outlives the program | One writer numbers and writes the events of all agents of a session |
| STATE-208 | A part of a file that the session changed is committed, as with `git add -p`, and the rest isn't | Git's record says which commit holds the file, and not which of its lines. To find out, each such file would have to be compared line by line with what the session wrote | The rest no longer counts at the top of the window. The page of `/diff` names it under "changed outside this session", and `c` shows it |
