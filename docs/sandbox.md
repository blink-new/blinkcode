# The sandbox

The agent's commands run in a sandbox that the operating system enforces: bubblewrap and a seccomp filter on Linux, Seatbelt on macOS. It is there so that a mistake of a model can't harm the computer. The code is in [`crates/sandbox`](../crates/sandbox).

## What a command can do

| | In the sandbox |
|---|---|
| **Write** | In the folders the caller names, usually the project, added folders and `/tmp`, and in a temporary folder of its own (`$TMPDIR`), which goes when the session ends |
| **Read** | Everything the person can read, except keys, logins, browsers, mail, what people typed into shells and our own sessions: [the list](../crates/sandbox/src/private.rs) and what the settings add |
| **Connect** | To servers it started itself, on `localhost` and on Unix sockets |
| **See** | The person's variables without those that look like keys, and on Linux only its own processes |

**Places that make other programs run something stay as they are**, also inside the project: `.blinkcode`, `.claude`, `.agents`, `.vscode`, `.mcp.json`, and in `.git` everything that holds or leads to settings and hooks: `config`, `config.worktree`, `commondir`, `hooks`, `modules` and `worktrees`. They can be read. They can't be changed, moved away, or made where there are none, and folders around something protected or hidden stay where they are. So `git init` in the project, `git worktree add` and commits in a submodule ask to run outside. Start-up files such as `.zshrc` and `~/.config/fish` are protected in the same way when they lie in a writable folder. Where `XDG_CONFIG_HOME` or `ZDOTDIR` has moved them, they are protected there too.

**The folder of our settings** can be read, because the scripts of skills lie there, and no command changes anything in it, wherever it lies: `~/.config/blinkcode`, below `XDG_CONFIG_HOME`, or in `BLINKCODE_HOME`. Someone can still work in that folder, or in a project below it. Then `settings.json` stays as it is, and what the person's own skills, agents, commands, output styles and instructions say opens one by one, like the places above: they can bring hooks, which count in every project without a question. The same goes for `~/.claude` and `~/.agents`, which we read too, and for a folder elsewhere that one of these is a link to. The locks in our cache folder are never open. Hidden in it are the two files that can hold a key: `settings.json`, where `mcp add` can put a token, and `provider-keys.json`. A test runs the program, gives it each kind of key, and fails when one ends up in a file that isn't hidden.

**One of these places can be opened** when the caller names it among the writable ones, for example after a yes of the person: `.vscode/tasks.json`, `.claude/skills/`, `.git/config`. It is open alone, also when it doesn't exist yet, and nothing beside or around it. A path that ends with `/` is a folder, any other a file. If the command leaves it untouched, it isn't made. A yes is for the path the person saw: when any part of it below a writable folder is a symbolic link by the time the command starts, the command is refused and told where the link leads. Never opened this way are our own settings, `.git` itself and what decides where Git finds its settings (`commondir`, `config.worktree`, `worktrees`, `modules`), nor anything hidden. On Linux a file in a protected folder can be written to but not replaced by another, so `mv new .vscode/tasks.json` fails there.

**Of two rules the more exact path counts.** For the same path, hidden beats protected beats writable. Something protected in a hidden folder stays hidden with it; only a writable folder that the caller names opens one.

**What the caller names beside that**, usually from the settings:

- `read_only`: places that stay as they are. This beats every permission to write, also one for a place inside and one that the person gave with a yes. A place that doesn't exist can't be made. On Linux a symbolic link there refuses the command, because it could be replaced.
- `readable`: places that we hide, or some in them, which may be read all the same. A folder around a hidden place doesn't name it. What the caller hides beats this for the same path.
- `unix_sockets`: sockets of programs outside. On Linux each has to exist when the command starts. Whoever listens there acts without a sandbox, so the socket of Docker or of the desktop's bus takes most of the sandbox away.

**`/tmp`** is shared with every program, so what a command writes there is there for all. Closed in it are the sockets of other programs and the temporary folders of other sessions.

**Caches:** Go, npm, pip and uv get a cache of their own for each project, in our cache folder. They need one that is writable, and one shared with the world outside would let a command leave something there for the person to run.

**A worktree** keeps its commits in another folder. `repository_of` finds it, and the program adds it for the project itself, never for a folder that a command names.

**Grants** open one point: `docker` its socket, which takes most of the sandbox away, and `keychain-git` the SSH agent, so that a command can sign commits with a key it can't read.

## Where nothing can be confined

`SandboxRunner::can_confine` tries it once, with a command that has to come back. When that fails, `why_unconfined` says why in one sentence, and `start` refuses every command that asks for the sandbox. Nothing runs without it in silence. No variable, setting of a project or model changes that answer.

- **Linux** needs bubblewrap 0.5 or newer, Linux 5.3 or newer, user namespaces and a whole `/proc`. Ubuntu forbids those to programs without a profile; [allow-sandbox.sh](../scripts/dev/allow-sandbox.sh) has the three commands that allow them to bubblewrap.
- **macOS** has everything. Inside another sandbox there can be no second one.
- **Windows** has no sandbox yet, and this version runs no commands there.

## How it is built

**Linux.** The command gets namespaces of its own for processes, network, users and shared memory. The whole disk is mounted read-only, then what is writable over it, then what is protected or hidden over that. `/dev`, `/proc` and `/run` are new. The filter refuses new namespaces and other parts of the kernel that a build doesn't need, and ends a program that talks to the kernel as a 32-bit one.

- A read-only mount doesn't stop a program from talking to a Unix socket. So `/run` is replaced, and every other socket that a program outside listens on is covered when the command starts.
- A place that doesn't exist can't be covered. An empty folder stands there while a command runs, which Git doesn't see, or in `.git` a file that says nothing. The last command that needs it takes it away, and the next start what a killed run left behind. The lock on it is held by the sandbox itself, so it lasts as long as anything runs in there.

**macOS.** A policy made for each command: [the fixed part](../crates/sandbox/src/macos/policy.sbpl), and rules for folders and ports. System services are allowed by name. The keychain, the clipboard and whatever opens other programs are not among them. macOS has no network of its own for a command, so every port that a program outside listens on is closed to it when it starts.

## What it doesn't cover

What follows can run something outside, without a question, when a command that means harm prepares it:

- **A repository further down in the project.** `.git` is protected at the top of a writable folder. A command can make a new repository below it with settings of its own, and add it to the project's index. Then the person's own `git status` runs what those settings say.
- **Hooks and settings that live in the project.** When `core.hooksPath` is a folder such as `.husky`, or `.git/config` includes a file of the project, a command can change them like any other file, and the next commit runs them. The same goes for `Makefile`, `package.json` and every other script that the person starts.
- **A single skill of the person that is a link into the project**, or a session that was started right in the folder of the skills. Commands can change what lies there like any other file, with the hooks it brings.
- **A rebase left unfinished** can hold `exec` lines, which run when the person continues it.
- **Files with two names.** When a file in the project is a hard link to one outside, as pnpm makes them, writing to it changes both.
- **`/tmp`** and what other programs expect to find there. Some keep caches of programs in it.

What can be reached or seen:

- **Sockets and ports that open later.** A program outside that starts to listen while a command runs can be reached: on Linux by a Unix socket in a folder the command sees, except `/run`; on macOS by a port on `localhost`. On Linux that also goes for a socket that a program in a container has put in such a folder, because the system's list has only those of its own network.
- **On macOS, the arguments and variables of the person's other programs.** The system gives them to every program of the same user, and no policy covers that call. Programs of the system itself are left out.
- **On Linux, what a command writes into an empty folder that stands for a missing place** goes nowhere, if it changes the folder's rights first. It may believe that it worked.
- **On Linux, a protected file that is replaced from outside** while a command runs, as `git config` does, loses its protection for that command.

What works differently:

- **On macOS, saved keys, for every program outside the sandbox.** Keys of providers and MCP servers lie in the keychain by way of Apple's own `security`, as those of GitHub's command line tool do. So any program you start can ask `security` for them without a question, also a command you allowed to run outside. A command in the sandbox can't. Made by our own program, an entry would be closed to others, and to our next version as well: macOS knows a program by its signature, and ours has none from Apple yet.
- **On macOS, `ps` and `top`** don't start, because they run as root. **Java** reaches its own servers on `localhost` only with `-Djava.net.preferIPv4Stack=true`. A program that starts a session of its own is confined, but isn't ended with its command.
- **Signing with GPG** needs to run outside.
- **Memory, processor time and disk space** are not limited.
- Hooks, MCP servers and the status line aren't commands of the agent, and don't run in the sandbox.
