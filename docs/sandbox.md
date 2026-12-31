# The sandbox

The agent's commands run in a sandbox that the operating system enforces: bubblewrap and a seccomp filter on Linux, Seatbelt on macOS. It is there so that a mistake of a model can't harm the computer. The code is in [`crates/sandbox`](../crates/sandbox).

## What a command can do

| | In the sandbox |
|---|---|
| **Write** | In the folders the caller names, usually the project, added folders and `/tmp`, and in a temporary folder of its own (`$TMPDIR`), which goes when the session ends |
| **Read** | Everything the person can read, except keys, logins, browsers, mail, what people typed into shells and our own sessions: [the list](../crates/sandbox/src/private.rs) and what the settings add |
| **Connect** | To servers that commands of the same session started, on `localhost`, and to its own Unix sockets. With the network allowed also to the hosts of the policy, through our proxy |
| **See** | The person's variables without those that hold a key, and on Linux only its own processes |

**Places that make other programs run something stay as they are**, also inside the project: `.blinkcode`, `.claude`, `.agents`, `.vscode`, `.mcp.json`, and in `.git` everything that holds or leads to settings and hooks: `config`, `config.worktree`, `commondir`, `hooks`, `modules` and `worktrees`. They can be read. They can't be changed, moved away, or made where there are none, and folders around something protected or hidden stay where they are. So `git init` in the project, `git worktree add` and commits in a submodule ask to run outside. Start-up files such as `.zshrc` and `~/.config/fish` are protected in the same way when they lie in a writable folder. Where `XDG_CONFIG_HOME` or `ZDOTDIR` has moved them, they are protected there too.

**The folder of our settings** can be read, because the scripts of skills lie there, and no command changes anything in it, wherever it lies: `~/.config/blinkcode`, below `XDG_CONFIG_HOME`, or in `BLINKCODE_HOME`. Someone can still work in that folder, or in a project below it. Then `settings.json` stays as it is, and what the person's own skills, agents, commands, output styles and instructions say opens one by one, like the places above: they can bring hooks, which count in every project without a question. The same goes for `~/.claude` and `~/.agents`, which we read too, and for a folder elsewhere that one of these is a link to. The caches of other projects are never open. Hidden in it are the two files that can hold a key: `settings.json`, where `mcp add` can put a token, and `provider-keys.json`. A test runs the program, gives it each kind of key, and fails when one ends up in a file that isn't hidden.

**One of these places can be opened** when the caller names it among the writable ones, for example after a yes of the person: `.vscode/tasks.json`, `.claude/skills/`, `.git/config`. It is open alone, also when it doesn't exist yet, and nothing beside or around it. A path that ends with `/` is a folder, any other a file. If the command leaves it untouched, it isn't made. A yes is for the path the person saw: when any part of it below a writable folder is a symbolic link by the time the command starts, the command is refused and told where the link leads. Never opened this way are our own settings, `.git` itself and what decides where Git finds its settings (`commondir`, `config.worktree`, `worktrees`, `modules`), nor anything hidden. On Linux a file in a protected folder can be written to but not replaced by another, so `mv new .vscode/tasks.json` fails there.

**Of two rules the more exact path counts.** For the same path, hidden beats protected beats writable. Something protected in a hidden folder stays hidden with it; only a writable folder that the caller names opens one.

**What the caller names beside that**, usually from the settings:

- `read_only`: places that stay as they are. This beats every permission to write, also one for a place inside and one that the person gave with a yes. A place that doesn't exist can't be made. On Linux a symbolic link there refuses the command, because it could be replaced.
- `readable`: places that we hide, or some in them, which may be read all the same. A folder around a hidden place doesn't name it. What the caller hides beats this for the same path.
- `unix_sockets`: sockets of programs outside. On Linux each has to exist when the command starts. Whoever listens there acts without a sandbox, so the socket of Docker or of the desktop's bus takes most of the sandbox away.

**`/tmp`** is shared with every program, so what a command writes there is there for all. Closed in it are the sockets of other programs, the temporary folders of other sessions, and what a session that is not kept (`--no-session-persistence`) has there until it ends.

**Caches:** Go, npm, pip and uv get a cache of their own for each project, in our cache folder. They need one that is writable, and one shared with the world outside would let a command leave something there for the person to run.

**Variables** that hold a key stay behind, also for a command without a sandbox: by their name, as `GITHUB_TOKEN`, or by what they say, as an address with a password in it (`postgres://user:password@db.example.com`). An address on this computer comes along. What the caller adds to a command is taken as it is, so the person can name one that has to go through. When a `GOPROXY` stays behind, Go fetches nothing instead of asking the public server for the names of private modules.

**Gradle and Maven** read what the person has already, and put what is new into the cache of the project. Gradle gets a folder of its own in there, with `GRADLE_RO_DEP_CACHE` for the person's packages and links to their settings and to each Gradle that `gradlew` has fetched. No daemon stays, because it would work for the next command with the walls of the first. Gradle's manual advises against sharing a cache that is in use: a build outside that fetches something at the same moment can make one inside fail, and never the other way round. Maven gets a second repository in front of the person's, from version 3.9 on. An older one, and one whose repository somebody has moved, reads the person's and can't write there, so `mvn install` runs outside.

**Without a network** package managers would try again and again: Cargo for 11 seconds, npm for more than a minute. So a command that has no network brings variables that let Cargo, uv, npm, pnpm and pip try once, and say the same as before. What the person or the project sets counts. None of them is told to be offline: Cargo would then take an old package that happens to be on the computer and write it into `Cargo.lock`, and a registry on this computer would be out of reach. Only the tools of Hugging Face have no such number, and get `HF_HUB_OFFLINE`, unless `HF_ENDPOINT` names a mirror.

**When the program ends, its commands end,** also when it is killed or crashes: within two seconds, first asked and then not. What was let go on purpose goes on. A sandbox that is only half built then goes as well, also when a start is given up. A small shell waits for that moment. It has one for the whole program, and reads in our notes in `/tmp` what still runs. When that shell was killed too, the next start ends what is left, but nothing of a container that shares `/tmp`, nor the other way round. This also goes for commands without a sandbox. What starts a session of its own, as a daemon does, is found only in the sandbox of Linux. Where we can't write to `/tmp`, commands without a sandbox run without that shell.

**A worktree** keeps its commits in another folder. `repository_of` finds it, and the program adds it for the project itself, never for a folder that a command names.

**The network** is closed until the caller allows it for a command, and then open only for the hosts in `NetworkPolicy`: a domain stands for everything below it and for all its ports, `*` for every domain, and a refusal beats a permission. A bare address counts only when it is named itself. The one way out is a proxy in our own process. It asks the policy first, so a refused name is never looked up. Then it looks up the name itself, once, and connects to exactly the address it checked. It refuses addresses of this computer and its neighbours, also public ones, of private networks and of clouds' own services. Programs find it through `http_proxy` and its relatives; one that ignores them reaches nothing. The address there has a password that is new for each session, and the proxy serves nobody without it. A host that was refused is in `take_refused_hosts`, to ask the person about, and `set_network_policy` counts at once: a yes for commands that run already, and a no for connections that are open. The name of the server in the first message of an encrypted connection has to be allowed too, because large networks serve many names at one address and go by that one. What begins like an encrypted connection and doesn't go on as one is refused. When our process ends, the proxy ends with it, and a command that still runs reaches nothing.

**Hosts of one command:** with `only_hosts` a command reaches those hosts and no others, for example because it has a key for them. Each has to be allowed for the session too, so the list never opens anything. A name means that host alone, and `*.example.com` the domain with all below it. The command has a way out of its own: neither it nor the other commands can use the other's, it reaches no server that another command started, and it gets no socket of a program outside, also not Docker's. A host that only its list is missing isn't in `take_refused_hosts`, because a yes for the session would change nothing. It stops what is sent to a wrong host. It doesn't stop a command that writes the key into a file, which the next command can read and send.

**Grants** open one point: `docker` its socket, which takes most of the sandbox away, and `keychain-git` the SSH agent, so that a command can sign commits with a key it can't read.

## Where nothing can be confined

`SandboxRunner::can_confine` tries it once, with a command that has to come back. When that fails, `why_unconfined` says why in one sentence, and `start` refuses every command that asks for the sandbox. Nothing runs without it in silence. No variable, setting of a project or model changes that answer.

- **Linux** needs bubblewrap 0.5 or newer, Linux 5.3 or newer, user namespaces and a whole `/proc`. Ubuntu forbids those to programs without a profile; [allow-sandbox.sh](../scripts/dev/allow-sandbox.sh) has the three commands that allow them to bubblewrap.
- **macOS** has everything. Inside another sandbox there can be no second one.
- **Windows** has no sandbox. Commands run there in the Bash of Git for Windows, those that only read at once and the others after a question, and a job object ends everything they started. A command can't have a terminal there yet, and stopping gives it no time to clean up, because Windows has no way to ask.

## How it is built

**Linux.** The command gets namespaces of its own for processes, users and shared memory, and one for the network that it shares with the other commands of the session. There are two of those: in the one for commands that may use the network, the proxy listens on `localhost`, on a socket made in there and served from outside. The whole disk is mounted read-only, then what is writable over it, then what is protected or hidden over that. `/dev`, `/proc` and `/run` are new. The filter refuses new namespaces and other parts of the kernel that a build doesn't need, and ends a program that talks to the kernel as a 32-bit one.

- A read-only mount doesn't stop a program from talking to a Unix socket. So `/run` is replaced, and every other socket that a program outside listens on is covered when the command starts.
- A place that doesn't exist can't be covered. An empty folder stands there while a command runs, which Git doesn't see, or in `.git` a file that says nothing. The last command that needs it takes it away, and the next start what a killed run left behind. The lock on it is held by the sandbox itself, so it lasts as long as anything runs in there. All sessions of a person keep these locks in one private folder in `/tmp`, so they know of each other also when their settings lie in different places.

**macOS.** A policy made for each command: [the fixed part](../crates/sandbox/src/macos/policy.sbpl), and rules for folders and ports. System services are allowed by name. The keychain, the clipboard and whatever opens other programs are not among them. macOS has no network of its own for a command, so every port that a program outside listens on is closed to it when it starts. The proxies of all sessions listen on ports of one small range, and every policy closes the whole range except the command's own proxy. So one that another session opens later is closed as well.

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
- **On macOS, a server that a command opens on all addresses** can be reached from the network, as it can without the sandbox. Whoever is in the same network could fetch what it offers.
- **On macOS, the arguments and variables of the person's other programs.** The system gives them to every program of the same user, and no policy covers that call. Programs of the system itself are left out.
- **On macOS, the way out of a later session, for a server that went looking for it.** A server can outlive its session, and may go on connecting to the port that the proxy of that session had. Two things keep it from the next one: the next proxy has another password, and no session takes a port while the process group that knows it still runs. But the password stands in the variables of each command, and those can be read, as said above. So a server that leaves its group and searches the variables of other programs can reach the hosts of the later session. One that only keeps using its old address can't.
- **On Linux, what a command writes into an empty folder that stands for a missing place** goes nowhere, if it changes the folder's rights first. It may believe that it worked.
- **On Linux, a protected file that is replaced from outside** while a command runs, as `git config` does, loses its protection for that command.

- **What an allowed host does.** The policy sees the name of a host, not what is sent there. Whoever may reach a host that takes files, such as a code host, can send any file there that the command can read. A server that several names share, as with large networks for content, can be reached under one and asked for another once the connection is encrypted, where nobody else can read, or in a tunnel without encryption, which we don't read. And a refused server can have another name that isn't refused.

What works differently:

- **On macOS, saved keys, for every program outside the sandbox.** Keys of providers and MCP servers lie in the keychain by way of Apple's own `security`, as those of GitHub's command line tool do. So any program you start can ask `security` for them without a question, also a command you allowed to run outside. A command in the sandbox can't. Made by our own program, an entry would be closed to others, and to our next version as well: macOS knows a program by its signature, and ours has none from Apple yet.
- **Behind a company's proxy** ours goes through that one, when `HTTPS_PROXY`, `HTTP_PROXY` or `ALL_PROXY` names it and it speaks HTTP or SOCKS 5. Its password stays with us. A proxy that only the settings of the system name isn't used, nor one that is itself reached over HTTPS. A name that nobody can look up here is for that proxy to find, and it may find a private address. `*` doesn't allow such a name when it is a single word or ends like one inside a company or a home (`.corp`, `.internal`, `.local` and the like); a rule that names it does.
- **On Linux a command sees empty folders that aren't in the project**, such as `.claude` and `.vscode`, and `.mcp.json` as a folder. They keep others from making something there while the command runs. `SandboxRunner::empty_folders` names them, for the model to be told. An empty folder is the only thing there that no other tool trips over: Git would add an empty file to the next commit, and copying a project fails on anything else. Looking afterwards whether something has appeared would be too late, because an editor or another agent outside reads these places at any time.
- **A program that encrypts the name of the server (ECH)** shows one name for a whole network instead, such as `cloudflare-ech.com`, and is refused with "unrecognized name" although the page is allowed. Switch ECH off in that program. Don't allow the shown name: it would open every site of that network. Programs learn how to encrypt the name from DNS, which they don't have in here, so this is rare.
- **Java tools don't know the proxy**, because they read no variable for it. So Gradle and Maven get a new package only outside.
- **Yarn since version 2, and Poetry,** know no second cache that is only read. They work with what is in the person's folders, and what has to be put there runs outside.
- **Only HTTP and HTTPS go through the proxy**, and what else speaks to it. SSH, and with it `git push` to an address like `git@…`, runs outside, and so do databases elsewhere.
- **A new crate** has to be fetched outside: Cargo has one folder for all projects, and a command that could write there could change what other projects build. Go, npm, pip and uv fetch into their own cache.
- **On macOS, Go can't check certificates**, so `go get` and programs written in Go reach no HTTPS host, and `curl` misses a few. They ask a service of the system, which would load any address that a certificate names, around the proxy.
- **On macOS, `ps` and `top`** don't start, because they run as root. A program that starts a session of its own is confined, but isn't ended with its command.
- **On macOS, Java** gets `-Djava.net.preferIPv4Stack=true` in `JAVA_TOOL_OPTIONS`, in a project of Gradle, Maven or sbt and for a command that names `gradle` or `mvn`. Without it Gradle doesn't start and no Java program reaches a server of its own. Each Java program then says on standard error that it has read this, and reaches no server that listens only on `::1`. Elsewhere nothing is set.
- **Signing with GPG** needs to run outside.
- **Memory, processor time and disk space** are not limited.
- Hooks, MCP servers and the status line aren't commands of the agent, and don't run in the sandbox.
