# Changelog

All notable changes of Blink Code, for the people who use it. The form is that of [Keep a Changelog](https://keepachangelog.com/en/1.1.0/). A version is published when it reaches `main`, and only with a section of its own here.

## [Unreleased]

### Added

- `/view` and Alt+O: see every call as a row, the whole output of each, or only the prompts and what came of them.
- Alt+S shows the steps of the work above the prompt, and Alt+X, pressed twice, stops all agents.
- A prompt that you put aside with Ctrl+S is still there after a restart, with its pictures.
- Skills can be completed in the middle of a prompt: `run the tests, then /com` and Tab.
- The line under the prompt names the pull request of your branch and how its checks stand, when `gh` is installed.

### Fixed

- What a command of your own printed stands in the conversation once, without the words that go to the model with it.

## [0.1.2] - 2026-12-31

Every start leads to a model now. With a sign-in that no longer worked, 0.1.0 and 0.1.1 answered each prompt with "Invalid API key" and showed no way on.

### Security

- A command in the background could swap a folder of your project for a link while `/undo` saved or brought back files, and files outside the project could then be read or written. Undo opens each folder without following a link now.
- A repository whose settings lead to another folder shows nothing of that folder to the model before you trust it.

### Added

- The first start offers three ways to a model: sign in with Blink, use your own key, or use a model on this computer. A key that is already in a variable is offered by its name. A pasted key is recognized, checked and kept in the keychain of the system, never in a file.
- `/login` and `/logout` inside a session. The conversation and what you were writing stay.
- When your AI balance is low or a limit of your key is nearly used up, one line says so.
- When Claude Code, Codex or OpenCode stopped halfway in a folder, `blinkcode` offers to go on there. Nothing is sent before your yes.
- `blinkcode dare` lets you destroy a copy of your project and brings it back.
- `sandbox.readable` opens a single place where keys are kept, for reading only, and `sandbox.network.unixSockets` a socket.
- `!` in an empty prompt runs a command of your own. The agent sees the command and its output with your next prompt. Tab completes it, and Ctrl+B lets it go on in the background.
- Several questions of the agent are one form: go back and forth, choose or write, and send all answers together.
- The mouse: click whatever a key can choose, and mark text to copy it as it was written. `screen.mouse: false` leaves the mouse to the terminal.
- What you paste is marked as somebody else's words, so nothing in it can count as your yes.
- `/mcp` shows your servers: what each one runs, its tools and its state. Let one in, switch it off, sign in, or start it again.
- Themes of your own in `~/.config/blinkcode/themes`, and those you have for OpenCode as they are.
- `/statusline` builds the line under the prompt from ready parts, or has the agent write a script for it.
- Attached pictures are drawn in terminals that can, such as kitty and Ghostty.
- The key files of Claude Code and OpenCode work as `keys.json`, copied or as a link.

### Changed

- That plan credits pay is said once, in one line. `blinkcode usage` has the numbers.

- A question about a call has a third answer: no, and what to do instead, in your own words.
- When a turn is over, each change is one row. `/diff turn` shows them again.

### Changed

- A new look: the B of Blink with an eye that narrows while it works, one left edge for everything, and a field to write in. What was proved is a green row, and the top of the window says what changed, with `/undo` beside it. It works in dark and light terminals, with 16 colors and with none.

### Fixed

- In Ghostty, WezTerm and GNOME Terminal, and in tmux with `focus-events on`, a question before a command took no answer: Enter did nothing, and `1` went into the prompt. The program and the terminal told each other about the focus without end, also while nothing happened.
- A sign-in that no longer works is said at the start, before you type, with the three ways beside it. After a new sign-in, a prompt that got no answer is sent again by itself. This also holds for the Free plan, for used-up money and when Blink can't be reached.
- A key in `BLINK_API_KEY` that no longer works is named, and after your yes it is passed over in this session.
- `blinkcode -p`, `doctor` and `auth status` say whose key was refused, where it is kept and which command helps.
- On Windows, the screen took no keys any more after another session was opened in it.
- With `--plain`, pasted lines are one prompt. Before, each line was one, and a line with `/exit` or `yes` in it had an effect.
- An effort that is chosen right after the first start is shown.
- Enter during a countdown to the next try makes that try at once, also when something was typed and deleted.
- A prompt and a setting are kept also when you leave right after them.
- When the program is ended from outside, it says how to come back to the session.
- `--inline`: over a slow line rows no longer come twice after the window got another size, and after Ctrl+Z the prompt stands below what the shell has printed.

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
- Limits for a day and for a month, over all sessions on this computer. At 80% one line says so.
- A company's rules can come from an address, and are fetched again every hour.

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
