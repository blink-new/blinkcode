# Edge cases of `release`

How to read this list: [edge-cases.md](../edge-cases.md).

## The parent moves on while agents run

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| AGENT-106 | A big update is installed while agents run | New version replaces the program file while 5 agents run; the running program then starts a child of itself | The running session uses its old version to the end or says that a restart is needed; no mix of versions; agents not killed | crash or hang, sometimes | [codex#51763](https://github.com/openai/codex/issues/51763) |

## Installation

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| STATE-129 | An update replaces the binary while a running process still writes state | Start version 1, install version 2 over the same path, save from v1 | The running process keeps a valid state writer and the update is atomic for future launches | loses data, common | ours |
| STATE-131 | A killed updater leaves a zero-byte executable | Kill during binary replacement and invoke the command | The old executable remains runnable or the launcher reports an incomplete update | crash or hang, sometimes | [pubs.opengroup.org](https://pubs.opengroup.org/onlinepubs/9699919799/functions/rename.html) |
| STATE-132 | A read-only install directory prevents an update but the tool deletes the old binary | Run update as a user without write permission | The update fails before deleting anything and gives a usable recovery message | loses data, common | ours |
| STATE-134 | An offline update retries forever through a proxy | Block the network and set an unreachable HTTP proxy | The updater uses bounded retries, preserves the current install, and offers offline diagnostics | crash or hang, common | ours |
| STATE-135 | A proxy redirects an update to an unexpected host | Return 302 from the update URL to an attacker host | The updater enforces allowed hosts and verifies signatures before replacing files | security, sometimes | [rfc-editor.org](https://www.rfc-editor.org/rfc/rfc9110) |
| STATE-136 | A signed update is verified against the wrong architecture | Install an arm64 artifact on x86_64 | The updater checks target triple and refuses an incompatible binary | crash or hang, common | ours |
| STATE-137 | Uninstall removes sessions stored outside the app directory | Install with a custom home and uninstall the binary | Uninstall leaves user sessions unless explicit deletion is requested | loses data, common | ours |
| STATE-138 | A partial uninstall leaves a launcher pointing at deleted state | Remove config while shell completion still launches the command | The launcher reports missing state and can recreate safe defaults | crash or hang, sometimes | ours |
