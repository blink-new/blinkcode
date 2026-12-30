# Features of `sandbox`

How to read this list: [parity.md](../parity.md).

## What a command can touch

| ID | What a person can do or notice | What a test must see | Tier | Sources |
|---|---|---|---|---|
| F-0459 | Commands the agent runs are confined by the operating system from the first start, on macOS and Linux | Without any setting, `touch ~/x` from the agent fails, and the message says it was the sandbox | core | CC-471 CC-485 CC-827 CX-004 CX-148 CX-149 OC-086 AG-061 |
| F-0460 | On Windows a command can't write outside the project either | On Windows, a write to the home folder is refused, by a program started from a script too | core | CX-151 |
| F-0461 | Under WSL 2 the Linux sandbox is used; where nothing can be enforced, the program says so and asks for every command | On WSL 2 a write to the home folder fails, and on WSL 1 no command runs without a question | common | CX-152 |
| F-0462 | A command can write in the project, in added folders and in a temporary folder of its own | A write to each works, and one to `/etc` and to the temporary folder of another session fails | core | CC-829 |
| F-0463 | A command can't read keys and logins | `cat` of an SSH key, of cloud credentials and of our own sign-in fails, and a normal file outside the project can be read | core | CC-483 CC-830 |
| F-0464 | A command has no network until you allow a domain, once or for good | `curl` to a host asks; after a yes it works, and after a yes for good the next session doesn't ask; an address that leads to this computer or a private network is refused | core | CC-499 CC-501 CC-509 CC-831 CX-147 CX-154 |
| F-0465 | Rules for domains, files and folders hold inside the sandbox as well | With a domain and a file refused, `curl` and `cat` fail in the sandbox although the network and the folder are allowed | common | CC-506 CC-832 |
| F-0466 | What runs in the sandbox needs no question; refusals, question rules and the guard against deletion still count | `npm test` runs unasked, and `git push` with a rule that asks still asks | core | CC-476 CC-833 |
| F-0467 | A command that fails because of the sandbox can ask to run outside it, with a reason; the settings can forbid that | After a yes it runs outside once; with `allowUnconfined` off, it never does | core | CC-475 CC-834 |
| F-0468 | Name commands that always run outside the sandbox and ask like any other | `docker ps` in the list runs outside after its question | common | CC-488 CC-835 |
| F-0469 | Refuse to run commands at all when the sandbox can't be enforced | Without `bwrap`, no command runs, and the message says how to install it | common | CC-489 CC-836 |
| F-0470 | Give a command a stand-in for a key; the real one is put in only on the way to the hosts you named | A command that prints the variable shows the stand-in, and the request to the named host has the key | common | CC-478 CC-479 CC-480 CC-481 CC-482 CC-484 CC-510 CC-837 OC-089 |
| F-0471 | Open or close single files and folders for commands, for reading and for writing | A command writes to a folder that was opened, and can't read a file that was closed, also inside the project | common | CC-490 CC-492 CC-493 CC-494 CC-495 CC-496 CC-497 |
| F-0472 | Loosen one point of the sandbox for a tool that needs it, such as containers inside it or Apple Events, without switching it off | The tool works with its setting, and `touch ~/x` still fails | niche | CC-472 CC-473 CC-474 CC-486 CC-487 CC-500 CC-503 |
| F-0473 | Send what commands load through the company's own proxy | A request from a command arrives at the scripted proxy, and one around it fails | niche | CC-507 CC-508 |
| F-0474 | Let commands open ports on this computer, or use named ports and Unix sockets | With `local` on, a test server answers a second command; a named port and a named socket work, and others are refused | common | CC-502 CC-505 CC-1393 |
| F-0475 | Reach a database or another service that isn't HTTP on an allowed host | A client of Postgres reaches the allowed host without settings of its own, and no other host | niche | CX-155 |
| F-0476 | Know what the sandbox doesn't cover: your own hooks, MCP servers, the status line and commands you type with `!` | `/sandbox` lists them, and a hook of yours can write outside the project | common | CC-838 |
| F-0477 | See and change what commands may touch with `/sandbox` | The chosen setting is in your file and holds for the next command; a missing helper program is named with how to install it | core | CC-221 CC-498 CC-828 |
| F-0478 | Run any command in the sandbox yourself with `blinkcode sandbox -- <command>` | `blinkcode sandbox -- touch ~/x` fails, and it prints what was refused | common | CX-031 |
| F-0479 | A company can require the sandbox and keep the list of exceptions to itself | A person's exception has no effect, and switching the sandbox off is refused with the policy's name | common | CC-491 CC-504 CC-1397 |

## How a command runs

| ID | What a person can do or notice | What a test must see | Tier | Sources |
|---|---|---|---|---|
| F-0480 | A command can print any amount without filling the memory or the screen | 1 GB of output leaves the program under its memory limit, with the start, the end and a file of the whole | core | CX-126 |
| F-0481 | Stopping a command stops everything it started | After Esc on a script with children and grandchildren none of them is alive | core | CX-063 |
| F-0482 | Choose which variables commands get; those that look like keys can be left out | With the setting on, `env` in a command shows no name with `TOKEN`, `KEY` or `SECRET` | common | CC-1281 CX-161 |
| F-0483 | Commands find the tools of your own shell, such as a `node` from a version manager, without loading its profile each time | A `node` that only the profile adds is found, and the profile is read once in a session | common | CC-1129 CC-1257 CC-1318 CX-142 |
| F-0484 | Commands, hooks and servers can see that they run inside Blink Code, and in which session and project | A command prints the session's id from a documented variable, and it equals the one in `/status` | common | CC-1032 CC-1068 CC-1256 CC-1314 CC-1320 CC-1321 |
| F-0485 | Put a program of yours in front of every command | Each command starts through it, and rules still judge the command behind it | common | CC-1258 |
| F-0486 | Be told when the disk or the memory is nearly full, before commands fail | Below the limit one line says how much is left, and the agent knows it too | niche | CC-1090 CC-1302 CC-1303 |
| F-0487 | Limit how much memory commands use together | On Linux, a command over the limit is ended, and the session goes on | niche | CC-255 CC-1291 CC-1292 |
| F-0488 | Another program of the same user can't read keys out of the running program | On Linux a debugger can't attach, no core file is written, and `LD_PRELOAD` from a project has no effect | common | CX-162 |
| F-0489 | Limit how often a script may run in one session, for automation that others can trigger | The call after the last allowed one is refused with the reason | niche | CC-1253 |
| F-0490 | Use a ready-made container for work without questions | The published container starts, and a host outside its list can't be reached | common | CC-963 |
| F-0491 | Helper programs such as `git` or `bwrap` are used only from where the system installed them | A `git` that a project puts first in the path is never started, and the message names it | niche | CC-017 CC-460 CC-477 CC-512 CC-1234 |
