# The sandbox

The agent's commands run in a sandbox that the operating system enforces: bubblewrap and a seccomp filter on Linux, Seatbelt on macOS. It is there so that a mistake of a model can't harm the computer. The code is in [`crates/sandbox`](../crates/sandbox).

## What a command can do

| | In the sandbox |
|---|---|
| **Write** | In the project, in added folders, in `/tmp`, and in a temporary folder of its own (`$TMPDIR`), which goes when the session ends |
| **Read** | Everything the person can read, except keys, logins, browsers, mail and what people typed into shells: [the list](../crates/sandbox/src/private.rs) and what the settings add |
| **Connect** | To servers it started itself, on `localhost` and on Unix sockets |
| **See** | Its own processes, and the person's variables without those that look like keys |

**Places that make other programs run something stay as they are**, also inside the project: `.git/config`, `.git/hooks` (those of submodules too), `.blinkcode`, `.claude`, `.agents`, `.vscode` and `.mcp.json`. They can be read. They can't be changed, moved away, or made where there are none, so `git init` in the project asks to run outside. When the home folder itself is writable, start-up files such as `.zshrc` are protected in the same way.

**Of two rules the more exact path counts.** For the same path, hidden beats protected beats writable.

**Caches:** Go, npm, pip and uv get a cache of their own for each project, in our cache folder. They need one that is writable, and one shared with the world outside would let a command leave something there for the person to run.

**A worktree** keeps its commits in another folder. `repository_of` finds it, and the program adds it for the project itself, never for a folder that a command names.

## Where nothing can be confined

`SandboxRunner::can_confine` tries it once, with a command that has to come back. When that fails, `why_unconfined` says why in one sentence, and `start` refuses every command that asks for the sandbox. Nothing runs without it in silence. No variable, setting of a project or model changes that answer.

- **Linux** needs bubblewrap 0.5 or newer, Linux 5.3 or newer and user namespaces. Ubuntu forbids those to programs without a profile; [allow-sandbox.sh](../scripts/dev/allow-sandbox.sh) has the three commands that allow them to bubblewrap.
- **macOS** has everything. Inside another sandbox there can be no second one.
- **Windows** has no sandbox yet, and this version runs no commands there.

## How it is built

**Linux.** The command gets namespaces of its own for processes, network, users and shared memory. The whole disk is mounted read-only, then what is writable over it, then what is protected or hidden over that. `/dev`, `/proc` and `/run` are new. The filter refuses new namespaces and other parts of the kernel that a build doesn't need, and ends a program that talks to the kernel as a 32-bit one.

- A read-only mount doesn't stop a program from talking to a Unix socket. So `/run` is replaced, and every other socket that a program outside listens on is covered when the command starts.
- A place that doesn't exist can't be covered. An empty folder stands there while a command runs, which Git doesn't see, and the last command that needs it takes it away. The lock on it is held by the sandbox itself, so a killed session changes nothing.

**macOS.** A policy made for each command: [the fixed part](../crates/sandbox/src/macos/policy.sbpl), and rules for folders and ports. System services are allowed by name. The keychain, the clipboard and whatever opens other programs are not among them. macOS has no network of its own for a command, so every port that a program outside listens on is closed to it when it starts.

## What it doesn't cover

- **Sockets and ports that open later.** A program outside that starts to listen while a command runs can be reached: on Linux by a Unix socket in a folder the command sees, except `/run`; on macOS by a port on `localhost`.
- **Files with two names.** When a file in the project is a hard link to one outside, as pnpm makes them, writing to it changes both.
- **Repositories inside the project.** `.git` is protected at the top of a writable folder and in the submodules it has. A command can make a new repository further down.
- **On Linux, a protected file that is replaced from outside** while a command runs, as `git config` does, loses its protection for that command.
- **On macOS, `ps` and `top`** don't start, because they run as root. **Java** reaches its own servers on `localhost` only with `-Djava.net.preferIPv4Stack=true`. A program that starts a session of its own is confined, but isn't ended with its command.
- **Memory, processor time and disk space** are not limited.
- What isn't a command of the agent: hooks, MCP servers and the status line.
