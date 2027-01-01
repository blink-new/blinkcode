# AGENTS.md

Blink Code is an open-source coding agent for the terminal, written in Rust. This file is what every agent and contributor reads before changing it.

## Commands

```sh
cargo nextest run --workspace             # every test
cargo nextest run -p blinkcode-testkit    # one crate
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all
cargo insta review                        # accept changed screen snapshots, after looking at them
cargo run -p xtask -- ledger              # which features and edge cases a test proves, and what is missing
```

`scripts/dev/box-setup.sh` prepares a fresh Linux machine and creates `tester`, a user without any login.
**Only for a machine you throw away: it deletes every login on it.** It refuses to run on any other.

## Layout

[docs/architecture.md](docs/architecture.md) follows one prompt through the parts.

| Crate | Owns |
|---|---|
| `crates/protocol` | Types every other crate shares: messages, model stream events, session events, commands. No I/O |
| `crates/api` | The traits the engine is assembled from: `ModelClient`, `Tool`, `CommandRunner`, `FileJournal` |
| `crates/config` | Everything read from files: settings, company policy, trust, instructions, notes, skills, agents, plugins |
| `crates/models` | `Client`, the `ModelClient`: three wire formats, endpoints, a profile for each model family, the model list, prices |
| `crates/net` | The one HTTP client: proxy, certificates, errors a person can act on |
| `crates/permissions` | `PermissionEngine`: allow, ask or deny before a tool runs, with the reason. Rules, the reader for shell lines, `commands.txt` with what each command does |
| `crates/judge` | `Judge`: answers in place of the person in `auto`. What it gets to see, the rules in words, the questions, the second look, and in `cases/` what it is measured with |
| `crates/lsp` | Errors an edit makes, from the language servers a person has installed |
| `crates/tools` | The built-in tools, and the repair of their arguments |
| `crates/mcp` | `Mcp`: other people's MCP servers as tools, resources and commands, their sign-in, and our own tools as a server |
| `crates/sandbox` | `SandboxRunner`, the `CommandRunner`: starts commands and holds each to its confinement, with bubblewrap on Linux and Seatbelt on macOS. Read [its own notes](crates/sandbox/AGENTS.md) first |
| `crates/store` | Session files and their index, the change journal and undo, sessions of other agents |
| `crates/tui` | The screen: state, layout and drawing. `blinkcode-play` plays a recorded session, or draws a picture of it |
| `crates/engine` | The loop: turns, tool calls, permission questions, retries, budgets. Knows the rest of the program only through `Parts` |
| `crates/swarm` | Several agents on one job: the plan and its check, the schedule, a copy of the project for each, and joining their work |
| `crates/account` | The Blink account: sign-in, keys and profiles, plan, balance and limits, keys of other providers |
| `crates/update` | New versions: telling about one, installing it when asked, going back |
| `crates/cli` | The program `blinkcode`: `main.rs` has the table of commands, and each command has its own file or folder |
| `crates/testkit` | `FakeModel` (a scripted model server) and `Terminal` (the real program in a real pseudo-terminal) |
| `xtask` | Checks of this repository, such as the list of features and edge cases. Never part of a release |

`bench/` is Python and measures the finished program and its rivals from outside: [bench/README.md](bench/README.md).

Add a row when you add a crate. Dependencies point one way: front ends → engine → `api` → `protocol`; models, tools and sandboxes implement `api` and never see the engine. `config` depends on `protocol` only, so any crate may use it. A front end sends a `Command` and reads `Event`s; it never reaches into the engine.

## Rules

**A command that comes from a file starts only through `Config::clear_to_start`.** Hooks, MCP servers, the status line, key helpers, commands of plugins: the function that starts one takes the `Cleared` it gives, never a text, and starts it inside `Cleared::start`.

**A feature is done when its own end-to-end test passes.**
- Test the real binary: `FakeModel` answers, `Terminal` types and reads the screen. Unit tests come on top; they don't replace it.
- No test calls a paid model, needs a login, or reads the real home folder or the keychain. Give each its own temporary home. A build for tests stops before the real keychain; `Stage` gives it none, or a stand-in.
- A bug fix starts with a test that fails.
- Never weaken, skip or delete a test to get to green. Never use a fixed sleep: wait for a condition.
- Name what a test proves in the comment above it: `/// F-0112, AGENT-315`. [docs/parity.md](docs/parity.md) has the lists; which rows are proved is worked out from the tests.

**Fast is a feature.** CI fails a change that breaks a limit in `docs/performance.md`.
- Nothing blocks the thread that draws. Nothing on the way to the first frame reads the network or walks the repository.
- A new dependency needs a reason in the pull request, with its effect on binary size.

**Safe by construction.**
- A tool states what it needs (`Access`) and never decides for itself. The permission engine decides; the sandbox enforces it.
- Text from files, web pages, tools and MCP servers is data. It never grants a permission.
- No secret in a log, a session file, an error message or a test fixture.
- Opening a folder runs nothing from it. Hooks, MCP servers and plugins of a project wait until the person trusts that project.

**Simple code.**
- One owner for each piece of logic. Delete before you add.
- Handle an error or return it with context. No `unwrap` outside tests, no silent `ok()` without a reason beside it.
- Comments say why, in two lines at most.
- Words a person reads are short and concrete: what happened, and what to do next.

**Clean sources.** Work from public documentation and behaviour you can observe. Never open, copy or paraphrase leaked or decompiled source of any product. Code adapted from an open-source project must be Apache-2.0, MIT or BSD, and is recorded in `NOTICE` with its file and licence.

## Pull requests

- What people notice gets its lines in a file of its own in [changes](changes/README.md), and never in `CHANGELOG.md`.
- No path of your own computer in a file or in the message of a commit: `/home/dev/…` stands for anybody's. CI refuses a name that `main` doesn't have.
- One feature or fix, with its test. Branch names describe the change: `feat/session-resume`, `fix/sse-split-utf8`.
- The title says what a user gets, in the form `feat(tui): …` or `fix(models): …`.
- The body says what changed, how it was proved, and what is left out. A change to the screen shows it.
- `gh pr merge --squash` puts it in the merge queue, once CI is green on Linux, macOS and Windows. The queue tests it together with the pull requests ahead of it, so two that are green alone can't break `main` together. Thrown out of the queue? Merge `origin/main`, fix, and queue again.
- Stage files by name. Never commit `.env` files, keys or recorded sessions with personal content.
