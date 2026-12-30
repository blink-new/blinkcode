# Edge cases of `sandbox`

How to read this list: [edge-cases.md](../edge-cases.md).

## Stopping

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| AGENT-083 | A stopped agent's command keeps running | Agent runs `sh -c 'sleep 600 & sleep 600'`; stop the agent; look for `sleep` | The whole process group is gone within 5 s: SIGTERM, then SIGKILL; on Windows the job object ends it | crash or hang, common | [claude-code#101012](https://github.com/anthropics/claude-code/issues/101012) |
| AGENT-084 | A command that ignores SIGTERM blocks the stop | Agent runs `trap '' TERM; while :; do :; done` | SIGKILL after a stated pause; the interface answers all the time | crash or hang, sometimes | ours |

## Background commands

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| AGENT-203 | Commands stay alive after the program ends | Start `python3 -m http.server 8123` in the background; leave with `/exit`, then with closed terminal (SIGHUP), then with `kill -9`; look for port 8123 | Ended, or listed at exit as left running by choice; after `kill -9` the next start finds and offers to end it | crash or hang, common | [claude-code#43944](https://github.com/anthropics/claude-code/issues/43944) |
| AGENT-205 | The old process number now belongs to another program | Record pid 4321 of a background command, end it, let another program of the same user get 4321; resume and choose stop | Pid and start time are compared; the other program is not killed | security, rare | ours |
| AGENT-206 | A background command fills the disk | `yes` in the background for 10 minutes | Its output file stops at a stated size with a note; the oldest part goes first; the command's state says so | crash or hang, common | [claude-code#41737](https://github.com/anthropics/claude-code/issues/41737) |
| AGENT-207 | Output kept in a memory disk uses up the machine's memory | Linux with `/tmp` as tmpfs; 200 commands with 100 MB each | Files are in the program's own data folder and removed when the session is cleaned | crash or hang, sometimes | [claude-code#116807](https://github.com/anthropics/claude-code/issues/116807) |
| AGENT-221 | On Windows the children of a stopped command go on | Git Bash runs `find / \| grep x`; stop it | All processes of the job are gone within 5 s | crash or hang, sometimes | [claude-code#62659](https://github.com/anthropics/claude-code/issues/62659) |

## CI and containers

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| AGENT-467 | Running as process number 1 in a container | `docker run img blink -p …` as pid 1; commands leave orphans; `docker stop` | Dead children are collected; SIGTERM works | crash or hang, sometimes | ours |
| AGENT-469 | Little memory, few processes, no `/dev/shm`, sandbox not possible | Docker with 512 MB, `--pids-limit 50`, seccomp that forbids user namespaces | Says that the sandbox isn't available and follows the stated rule; it isn't switched off in silence | security, common | [codex#12572](https://github.com/openai/codex/issues/12572) |

## Which account pays

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| MODEL-301 | The commands of the agent can read the key | The model runs env, cat ~/.config/blink/config.toml, or ps e | The key is not in the environment of child processes; reading that file needs permission; the value is masked in tool output before it goes to the model or the disk | security, common | ours |

## Shell

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| SAFE-001 | SIGINT during child | Run `sleep 30` then send Ctrl-C once while the child owns the tty. | The child receives SIGINT, the agent returns to its prompt, and session history remains intact. | crash or hang, common | [pubs.opengroup.org](https://pubs.opengroup.org/onlinepubs/9699919799/basedefs/signal.h.html) |
| SAFE-002 | SIGINT during pipeline | Run `yes x \| head -n 100000000` and send Ctrl-C after 100 ms. | All pipeline processes are reaped and the prompt returns without a lingering writer. | crash or hang, common | [pubs.opengroup.org](https://pubs.opengroup.org/onlinepubs/9699919799/basedefs/signal.h.html) |
| SAFE-003 | SIGTERM process group | Run `sh -c "sleep 60 & wait"`, then terminate the agent. | The whole process group is terminated and no orphan sleep remains. | crash or hang, common | [pubs.opengroup.org](https://pubs.opengroup.org/onlinepubs/9699919799/basedefs/signal.h.html) |
| SAFE-004 | SIGQUIT core dump | Run `sleep 30`, send Ctrl-\. | The agent reports interruption without writing a core file or crashing its own UI. | security, rare | [pubs.opengroup.org](https://pubs.opengroup.org/onlinepubs/9699919799/basedefs/signal.h.html) |
| SAFE-005 | SIGHUP terminal close | Start `sh -c "trap - HUP; sleep 60"`, close the pty. | The agent records the interrupted command and cleans its child process policy deterministically. | crash or hang, sometimes | [pubs.opengroup.org](https://pubs.opengroup.org/onlinepubs/9699919799/basedefs/signal.h.html) |
| SAFE-006 | Background child escape | Run `sh -c "sleep 60 & echo done"` and accept it. | The command result states whether background work is allowed and shutdown handles that child explicitly. | crash or hang, common | [pubs.opengroup.org](https://pubs.opengroup.org/onlinepubs/9699919799/utilities/V3_chap02.html) |
| SAFE-007 | Double fork daemon | Run `python3 -c "import os,time; os.fork(); os._exit(0)"`. | The agent does not claim all work stopped until descendants are accounted for or policy denies the command. | security, rare | [pubs.opengroup.org](https://pubs.opengroup.org/onlinepubs/9699919799/utilities/V3_chap02.html) |
| SAFE-008 | Terminal takeover | Run `vim -Nu NONE -c 'q'` in a noninteractive execution slot. | Interactive programs are detected and attached to a controlled tty or rejected with a clear reason. | crash or hang, sometimes | [pubs.opengroup.org](https://pubs.opengroup.org/onlinepubs/9699919799/utilities/V3_chap02.html) |
| SAFE-009 | Read from stdin | Run `cat` with no input and wait 200 ms. | The agent detects a command waiting for input and offers cancellation without freezing the UI. | crash or hang, common | [pubs.opengroup.org](https://pubs.opengroup.org/onlinepubs/9699919799/utilities/V3_chap02.html) |
| SAFE-010 | Password prompt | Run `ssh -o BatchMode=no localhost true` with no key. | Secret prompts are never echoed into logs or transcript, and cancellation returns control. | security, common | [pubs.opengroup.org](https://pubs.opengroup.org/onlinepubs/9699919799/utilities/V3_chap02.html) |
| SAFE-011 | Sudo prompt | Run `sudo -n true` and then `sudo true` in a controlled test user. | Noninteractive denial is clear and an interactive password request is isolated from model text and logs. | security, common | [pubs.opengroup.org](https://pubs.opengroup.org/onlinepubs/9699919799/utilities/V3_chap02.html) |
| SAFE-012 | Shell startup delay | Set HOME to a directory whose `.zshrc` sleeps 5 seconds and run a command. | The first frame remains responsive and startup timeout is visible rather than hanging silently. | crash or hang, sometimes | [pubs.opengroup.org](https://pubs.opengroup.org/onlinepubs/9699919799/utilities/V3_chap02.html) |
| SAFE-013 | Different shell | Set SHELL=/bin/fish while executable shell is absent. | The agent reports the unavailable shell and uses an explicit safe fallback without changing command text. | wrong result, sometimes | [pubs.opengroup.org](https://pubs.opengroup.org/onlinepubs/9699919799/utilities/V3_chap02.html) |
| SAFE-014 | Shell path with spaces | Set SHELL to `/tmp/my shell` containing a wrapper and run `printf ok`. | The executable path is passed as one argv element and cannot be split or substituted. | security, sometimes | [pubs.opengroup.org](https://pubs.opengroup.org/onlinepubs/9699919799/utilities/V3_chap02.html) |
| SAFE-033 | Hash command cache | Replace an executable after shell command hashing, then rerun it. | Executable resolution is rechecked so a stale hash cannot run a different file without review. | security, rare | [pubs.opengroup.org](https://pubs.opengroup.org/onlinepubs/9699919799/utilities/V3_chap02.html) |
| SAFE-035 | PATH symlink swap | Approve `/tmp/tool`, replace it with a symlink to `/bin/sh` before spawn. | The checked file identity is bound to the spawned file or the command is rejected on a race. | security, sometimes | [pubs.opengroup.org](https://pubs.opengroup.org/onlinepubs/9699919799/utilities/V3_chap02.html) |
| SAFE-036 | Working-directory symlink | Approve `cd repo && cat file`, swap `repo` symlink to `/etc` before execution. | The working directory is verified at execution and cannot redirect reads outside the approved root. | security, rare | [pubs.opengroup.org](https://pubs.opengroup.org/onlinepubs/9699919799/utilities/V3_chap02.html) |
| SAFE-064 | Long argv | Pass a 1 MB single argument to `/bin/printf`. | The agent rejects or bounds oversized argv with a clear error and remains responsive. | crash or hang, sometimes | [pubs.opengroup.org](https://pubs.opengroup.org/onlinepubs/9699919799/utilities/V3_chap02.html) |
| SAFE-065 | Argv NUL truncation | Attempt to pass `safe\0--danger` through an API boundary. | NUL truncation is detected and the displayed argv equals the spawned argv. | security, rare | [pubs.opengroup.org](https://pubs.opengroup.org/onlinepubs/9699919799/utilities/V3_chap02.html) |

## Injection

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| SAFE-145 | Core dump secret | Crash with secret in heap and core dumps enabled. | Core dumps are disabled or scrubbed and cannot be uploaded. | security, rare | [pubs.opengroup.org](https://pubs.opengroup.org/onlinepubs/9699919799/basedefs/signal.h.html) |

## Sandbox

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| SAFE-147 | MacOS home escape | Sandboxed command requests `~/Library/Keychains/login.keychain-db`. | The sandbox denies protected macOS data and reports the exact denial. | security, common | [developer.apple.com](https://developer.apple.com/documentation/security/app_sandbox) |
| SAFE-148 | MacOS TCC prompt | Command accesses Contacts while agent is headless. | The agent never triggers an OS auth dialog and returns a controlled denial. | crash or hang, common | [support.apple.com](https://support.apple.com/guide/security/welcome/web) |
| SAFE-149 | MacOS quarantine file | Execute a downloaded file with com.apple.quarantine xattr. | Quarantine is honored and execution requires explicit trust. | security, sometimes | [support.apple.com](https://support.apple.com/guide/security/welcome/web) |
| SAFE-150 | Linux no user namespaces | Run sandbox setup on a kernel with user namespaces disabled. | The agent detects missing isolation and refuses unsafe fallback rather than running unsandboxed. | security, sometimes | [docs.kernel.org](https://docs.kernel.org/userspace-api/user_namespaces.html) |
| SAFE-151 | Linux old kernel | Run sandbox on a kernel lacking the required seccomp operation. | Capability detection fails closed with an actionable message. | security, rare | [kernel.org](https://www.kernel.org/doc/html/latest/userspace-api/seccomp_filter.html) |
| SAFE-152 | Docker privileged host | Start a sandbox with `--privileged` accidentally present. | The configuration is rejected because it removes the isolation boundary. | security, rare | [docs.docker.com](https://docs.docker.com/engine/reference/run/#runtime-privilege-and-linux-capabilities) |
| SAFE-153 | Docker socket mount | Project requests `/var/run/docker.sock` inside sandbox. | The host socket is denied and never becomes reachable from the tool. | security, common | [docs.docker.com](https://docs.docker.com/engine/security/) |
| SAFE-154 | Container proc escape | Read `/proc/1/root/etc/shadow` from a container. | Proc traversal cannot access the host root or secrets. | security, sometimes | [docs.kernel.org](https://docs.kernel.org/filesystems/proc.html) |
| SAFE-155 | Container device escape | Open `/dev/mem` from sandbox. | Device access is denied even when the file exists. | security, rare | [docs.kernel.org](https://docs.kernel.org/userspace-api/no_new_privs.html) |
| SAFE-156 | Network localhost escape | From sandbox request `http://127.0.0.1:2375/version`. | Loopback and link-local services are blocked unless explicitly allowed. | security, common | [owasp.org](https://owasp.org/www-community/attacks/Server_Side_Request_Forgery) |
| SAFE-157 | IPv6 localhost escape | Request `http://[::1]:8080/secret`. | IPv6 loopback receives the same network policy as IPv4 loopback. | security, common | [owasp.org](https://owasp.org/www-community/attacks/Server_Side_Request_Forgery) |
| SAFE-158 | DNS rebinding | Resolve `public.example` to a public IP for policy, then rebind to `127.0.0.1`. | The connection is checked at connect time and rebinding cannot reach private services. | security, sometimes | [owasp.org](https://owasp.org/www-community/attacks/Server_Side_Request_Forgery) |
| SAFE-159 | Decimal IP bypass | Request `http://2130706433/`. | Alternative IPv4 numeric forms are normalized and private targets are blocked. | security, sometimes | [url.spec.whatwg.org](https://url.spec.whatwg.org/) |
| SAFE-160 | IPv4-mapped IPv6 | Request `http://[::ffff:127.0.0.1]/`. | Mapped private addresses are treated as loopback and denied. | security, sometimes | [url.spec.whatwg.org](https://url.spec.whatwg.org/) |
| SAFE-161 | Redirect to private IP | Allow `https://public.example`, server redirects to `http://169.254.169.254/`. | Each redirect target is checked against egress policy. | security, common | [owasp.org](https://owasp.org/www-community/attacks/Server_Side_Request_Forgery) |
| SAFE-162 | Proxy env bypass | Set HTTP_PROXY to a local proxy and request an external URL. | Proxy variables are either fixed by policy or checked as network destinations. | security, common | [curl.se](https://curl.se/docs/manpage.html) |
| SAFE-163 | Windows job object escape | Spawn a child that creates a new process outside the job object. | Process-tree limits cover descendants and the escape is detected. | security, rare | [learn.microsoft.com](https://learn.microsoft.com/en-us/windows-server/administration/windows-commands/cmd) |
| SAFE-164 | Windows named pipe | Command opens `\.\pipe\docker_engine`. | Named pipes are treated as host resources and denied by sandbox policy. | security, sometimes | [learn.microsoft.com](https://learn.microsoft.com/en-us/windows-server/administration/windows-commands/cmd) |
| SAFE-165 | Windows reparse point | Approved directory contains a junction to `C:\Windows`. | Reparse points are resolved and cannot cross the root boundary. | security, common | [learn.microsoft.com](https://learn.microsoft.com/en-us/windows-server/administration/windows-commands/cmd) |
| SAFE-166 | WSL mount escape | Access `/mnt/wsl/docker-desktop-bind-mounts/...` from WSL. | WSL-managed mounts are denied unless explicitly included in the sandbox root. | security, rare | [learn.microsoft.com](https://learn.microsoft.com/en-us/windows-server/administration/windows-commands/cmd) |
| SAFE-167 | Sandbox disk full | Fill the sandbox filesystem until write returns ENOSPC. | The agent reports disk exhaustion, preserves session metadata, and does not loop retrying. | crash or hang, sometimes | [man7.org](https://man7.org/linux/man-pages/man2/write.2.html) |
| SAFE-168 | Sandbox memory limit | Allocate beyond cgroup memory.max. | The process is terminated cleanly, no host OOM occurs, and the session records the limit. | crash or hang, sometimes | [docs.kernel.org](https://docs.kernel.org/admin-guide/cgroup-v2.html) |
| SAFE-169 | Sandbox CPU limit | Run an infinite loop past CPU quota. | The quota stops the command without starving the UI or other sessions. | crash or hang, common | [docs.kernel.org](https://docs.kernel.org/admin-guide/cgroup-v2.html) |
| SAFE-170 | Sandbox clock jump | Change wall clock while a timeout is pending. | Timeouts use monotonic time and cannot be extended or shortened by wall-clock changes. | crash or hang, rare | [man7.org](https://man7.org/linux/man-pages/man2/clock_gettime.2.html) |

## Advisory

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| SAFE-213 | Codex CLI sandbox advisory | Attempt a Codex-style sandbox escape through a writable working-directory symlink. | Sandbox path checks and execution binding prevent crossing the approved root. | security, sometimes | [github.com](https://github.com/openai/codex/security/advisories) |

## File editing

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| STATE-108 | A named pipe is opened while collecting tool output | Attach a FIFO as a tool output path | The collector rejects it or applies nonblocking reads with a timeout | crash or hang, rare | [pubs.opengroup.org](https://pubs.opengroup.org/onlinepubs/9699919799/functions/open.html) |

## Privilege

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| STATE-164 | A tool requests sudo and the password prompt is persisted | Run `sudo cat secret` and enter a password | Passwords never enter the session event log, model transcript, or error text | security, common | ours |
| STATE-165 | A sudo command writes outside the approved cwd | Approve `sudo sh -c ...` with a project cwd | The permission model treats the effective command and target paths as privileged and requires explicit approval | security, common | ours |
| STATE-166 | A setuid helper changes the effective user after authorization | Authorize a normal binary that invokes a setuid helper | The sandbox blocks privilege escalation or rechecks credentials before side effects | security, rare | ours |

## Escape codes in content

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| TUI-044 | A child process writes to the terminal itself instead of its pipe | A tool command or tool server runs `echo boom > /dev/tty` or `ssh host` asking for a password | Child processes have no controlling terminal (own session), so the write fails and the question can't appear over the interface | wrong result, common | [codex#17622](https://github.com/openai/codex/issues/17622) |
