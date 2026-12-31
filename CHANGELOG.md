# Changelog

All notable changes of Blink Code, for the people who use it. The form is that of [Keep a Changelog](https://keepachangelog.com/en/1.1.0/). A version is published when it reaches `main`, and only with a section of its own here.

## [Unreleased]

### Security

- **A yes to the network opens the host a command needs, and nothing else.** Before, `npm install` ran outside the sandbox after your yes, so the script of a package could read your keys. Now it stays inside, and only its registry opens. Rules you have saved, such as `Bash(npm install:*)`, keep working and now mean the same.
- What only works outside the sandbox and would start code of the project there, such as `git push` with a `pre-push` hook, `npm publish` or `docker compose up`, asks you each time. The question names the hook, and Enter means no.
- `sandbox.network.allowedDomains` in a file of a project opens nothing any more. It counts in your own settings.
- A saved `Bash(curl:*)` no longer reaches devices in your own network without a question.

### Added

- `Bash(network:example.com)` in your rules opens a host for every command, and `Bash(network:localhost:5432)` a port of this computer.
- `--secret-env NAME` lends one command a key that the agent never sees: `STRIPE_KEY=… blinkcode -p "list our Stripe plans" --secret-env STRIPE_KEY`.
- `!` in an empty prompt runs a command of your own. The agent sees the command and its output with your next prompt. Tab completes it, and Ctrl+B lets it go on in the background.
- Several questions of the agent are one form: go back and forth, choose or write, and send all answers together.
- The mouse: click whatever a key can choose, and mark text to copy it as it was written. `screen.mouse: false` leaves the mouse to the terminal.
- What you paste is marked as somebody else's words, so nothing in it can count as your yes.

### Changed

- A server that the agent has started is reached without a question.
- "Don't ask again" covers a folder of the project after a change in it, and `npx tsc` with any words after it.
- When a command fails because a host was closed, the question names that host, and after a yes the command starts again.

### Fixed

- With `--plain`, pasted lines are one prompt. Before, each line was one, and a line with `/exit` or `yes` in it had an effect.
- An effort that is chosen right after the first start is shown.

## [0.1.1] - 2026-12-31

`npm install -g blinkcode` is all it takes now. Who has it as `@blinkdotnew/blinkcode` gets the same versions there.

### Security

- A command in the background could swap a file for a link while the agent read or changed it, and the agent then used a file from elsewhere. Only the place that was allowed is opened now. A question about a file behind a link says where it leads.
- Looking at a repository starts no program that its settings name, whatever version of Git you have.
- On a line that hangs, a key could answer a question that was not on your screen yet. Now an answer counts only when your terminal has shown the question.
- `sandbox.readOnly` and `sandbox.unreadable` close these places to every command in the sandbox, also to one that hides the name in a script.

### Added

- The package `blinkcode`.
- A provider of your own can be described in full in the settings, with its models, windows and prices.

### Changed

- Fewer questions for commands in the sandbox: `uv run`, `go mod tidy` and `npx` with a program of the project, deleting a cache that Git ignores, and what a session made itself in `/tmp`.
- Commands that end with a run are gone when the run is.

### Fixed

- A session goes on when something in it is larger than the window of the model: a message, a picture, a result or an instruction file. Rules such as "never push" stay in it word for word.
- What a stopped command had printed is not lost.
- Two sessions in one project leave no empty folder behind.
- On Windows, a status line whose command has quotes in it works, and a command that was let go can go on printing.
- An installation that npm could not complete yet says so, and how to repair it.

## [0.1.0] - 2026-12-31

The first release, an early preview.

### Added

- Sessions in the terminal and single runs with `blinkcode -p`.
- Models of Blink's gateway, of other providers with your own key, and on your computer.
- A sandbox for commands on macOS and Linux, and `/undo` for everything a turn changed in the project.
- `/diff` for what changed, `/keys` for shortcuts of your own, and `--inline` to stay in the terminal's scrollback.
- Commands on Windows, in the Bash of Git for Windows, after a question for all that do more than read.
- Rules for what may run: `allow`, `ask` and `deny`, written as for Claude Code.
- Agents, goals, `blinkcode review`, skills, hooks, plugins and MCP servers.
- Tokens and dollars on the screen, and limits for both.

### Not there yet

- A sandbox on Windows.
- Changing the provider within a session.
