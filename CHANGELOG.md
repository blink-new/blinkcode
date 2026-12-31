# Changelog

All notable changes of Blink Code, for the people who use it. The form is that of [Keep a Changelog](https://keepachangelog.com/en/1.1.0/). A version is published when it reaches `main`, and only with a section of its own here. What comes next is in [changes](https://github.com/blink-new/blinkcode/tree/main/changes).

## [Unreleased]

## [0.1.3] - 2026-12-31

Press Esc to stop a task and get your queued messages back. If agents keep running, Blink Code tells you how to stop them. You can keep typing when a question appears without accidentally approving a command. The new layout keeps your request in view and gives you room to compare models (`/model`), add servers (`/mcp`), check costs (`/usage`) and change settings (`/config`).

### Security

- Fixed unintended keyboard approvals.
- Pasted text can't approve plans or answer permission prompts.
- You must see what “Don't ask again” covers before confirming.
- Approval prompts show full paths and require enough room to read the request.
- Company rules for modes and models apply to all agents throughout the session.
- `companyRulesOnly` restricts automatic approvals to company rules.
- MCP keys now use the system keychain. At startup, keys in your own Blink Code settings move there; settings of other tools stay untouched. Version 0.1.2 can't read keys that have moved.
- `blinkcode uninstall --data` also removes saved MCP sign-ins.
- Pasted `!` commands wait for Enter.
- `/diff` hides the contents of sensitive files such as `.env`. After `@`, they appear only when you type the whole name.
- In pull request and merge queue builds, `blinkcode -p` uses only the base branch for project instructions, settings, skills and hooks. If it's missing, Blink Code skips them.
- If several providers match a key, you choose which receives it.
- Fixed file permission checks and cancellation across parallel agents.

### Added

#### Models, servers and settings

- `/model` shows context size, prices, switching costs and who receives your conversation. Search or pick from recent models and eight recommendations.
- In `/model`, Tab changes how long the model thinks. Left and Right move the cursor. `/effort` lists supported levels.
- `/mcp` lets you review and add servers from Claude Code, Codex, Cursor and other tools.
- `blinkcode mcp import` supports `opencode.jsonc`, sign-in settings and commands that generate headers.
- `/config` saves common settings with Enter. Use `/config key=value` for others.
- `blinkcode import` previews Codex and OpenCode settings. It skips keys, preserves originals and asks before enabling project code or relaxing protections.
- `/skills` lists and searches skills and commands. `/agents` lists available agents.

#### Agents and goals

- Ctrl+T shows up to three agents side by side. Type to filter, press a number to open one or Esc to close.
- Press Ctrl+X twice to stop the selected agent or Alt+X twice to stop them all and keep your session open.
- After a crash, resume agents under current permissions. Reports list changed files, failed edits and the last command's result.
- `/goal`, `/loop` and `/schedule` work interactively as well as with `-p`. Press `s` to stop a goal or `x` to remove a scheduled prompt.
- `/goal clear` and `/goal off` stop a goal. `/goal go on` and `/goal resume` continue a paused goal.
- `/undo` reverses a goal in one step and restores its prompt.

#### Sessions and tools

- Copy a session with `/fork`, name it with `/rename` or search it with `/search`.
- Updates include a one-line summary. Read more in `/changelog`.
- `blinkcode app-server` runs sessions for editors and scripts over standard input and output, one JSON message per line. The client handles approvals.
- `blinkcode mcp serve` shares file and web tools under your rules and hooks. It blocks shell commands and anything requiring approval.
- Gradle and Maven 3.9+ can use cached packages in the sandbox. [Fetch missing packages outside it](docs/sandbox.md).
- `--debug` adds a `times` line per request with connection, upload, first byte and first word timings.

### Changed

#### Permissions and review

- The modes are now Ask first, Accept edits, Plan mode, Auto mode, Allowed only and Full access. Try `/mode accept edits`.
- If you started with Full access, Shift+Tab and `/mode` can switch back to it.
- Approval prompts distinguish new files from edits and show how long approval lasts. You can decline and suggest what to do instead. Plans stay in the conversation whatever you answer. The timer pauses while you decide.
- `sandbox.readable` allows reads without asking when you name the exact key file.
- Personal MCP servers start in separate folders without per-project approval. Set `cwd` or use a path like `./server.js` to start in the project. Check with `blinkcode mcp get NAME`.
- `blinkcode mcp list` shows replies as they arrive and waits up to 10 seconds.
- Automatic reviews are off by default. Set `review.when` to enable them. `/review` now starts a review, like `blinkcode review`.

#### Keys and pages

- `?` shows common shortcuts. `/help` lists all. `blinkcode -h` fits one screen. `--help` groups all options.
- The list after `@` starts with recently changed files.
- `/help`, `/status`, `/usage`, `/context`, `/plan`, `/hooks` and `/diff` open on separate pages. Scroll with `j` and `k`. Close with Esc or `q`.
- In the `/` menu, Enter runs commands without arguments. For commands and skills with arguments, Enter completes the name. Press Enter again to send.
- Spaces in command and skill names become dashes.
- Page Up and Page Down scroll lists. Esc restores your draft from the Ctrl+P menu. Ctrl+C does the same in Ctrl+R search.
- Ctrl+O expands long output. Press `/` to search, even while it loads, or Enter on a prompt to see instructions and hook messages.
- Alt+S toggles steps. Alt+O switches views. `/view verbose` keeps the model's thinking visible between steps.
- Use `/undo` in place of the old `u` shortcut. Click `/diff turn` or `/undo` in the header without losing your draft.
- `/usage` shows remaining plan credits, reset date, session cost and 7 days of usage. Press `d` for tokens.
- Outside `/usage`, costs appear for limits and spending decisions. Set `screen.cost: true` to always show them.
- `/context` shows how much space your files and servers take. Press `d` for details.
- `/status` (or `/doctor`) shows settings, setup issues and how to resume. `/hooks` shows hook activity. Manage project trust with `/trust`.
- The header counts uncommitted files in Git projects. Small changes stay expanded. `/undo` groups ignored files and restores them too.
- Answers wrap at 88 columns unless you change `screen.proseWidth`. Code uses the full width.
- First-time setup accepts clicks. `--plain` prints setup once for screen readers. `--inline` uses your terminal's scrollback.
- Replies start sooner with early connections and compressed requests to Blink.
- With many skills, requests carry at most 4,000 tokens about them, down from 20,000. The model searches for the rest.
- The model sees both ends of large pastes and can read the rest.

### Removed

- Retired `plansDirectory` and eight unused `screen` settings (`syntaxColors`, `autoScroll`, `tips`, `workingWords`, `turnTime`, `suggestions`, `timeFormat` and `reasoning`). Existing settings files still work.

### Fixed

#### Work and spending

- On macOS and Linux, killing Blink Code stops its commands, except those you explicitly detached.
- Messages reach the main agent while others work. Drafts stay separate. Only the main conversation queues messages.
- Stopping returns messages queued with Tab to the prompt. If you're typing, recover them with Ctrl+S.
- `--max-budget-usd` and `--max-tokens` account for thinking and parallel agents. The run stops if the budget can't cover at least 2,000 tokens for a long answer.
- Goals require fresh checks and stop after three rounds without progress, even before the default 8-hour limit. Missing prices and exhausted budgets have distinct messages.
- Failed checks stay visible until the same tests pass. Edits invalidate earlier results. Skipped checks don't count as passes.
- `/trust` picks up changed hooks and applies trust decisions without restarting.
- Undo skips scans of your entire home folder. Read-only commands start immediately. Other commands wait up to 150 ms for backups, or 10 seconds for destructive commands. `/undo` warns about incomplete coverage.

#### Typing and sessions

- `blinkcode login` checks another provider's key before saving it, then uses that provider's models.
- `blinkcode help`, `blinkcode help <command>` and `blinkcode version` work signed out. A single word such as `blinkcode setup` waits for Enter.
- Ctrl+Y restores consecutive cuts with Ctrl+W, Ctrl+U and Ctrl+K. `Ctrl+_` undoes typing in modern terminals.
- On Linux, Ctrl+V recognizes text copied alongside an image.
- Ctrl+G falls back to nvim, vim, vi or nano if your editor is missing. Ctrl+Z returns cleanly to the shell.
- `blinkcode --resume` without a session opens the list. Resuming works immediately after exit. `--continue` finds sessions with just a goal or scheduled prompt.
- You can send a message just as a task ends. Sent messages stay visible until the agent reads them. `/clear` keeps your model, thinking level and theme. `/clear`, `/resume` and `/fork` keep what you type during the switch. Sessions containing only `!` commands are saved.
- `screen.notify`, `screen.terminalTitle`, `screen.respectGitignore`, `screen.screenReader`, `commands.timeoutMs`, `commands.shell` and `gitInstructions` now take effect. `/doctor` flags inactive settings.
- On Windows, `blinkcode update` and `blinkcode uninstall` wait up to 10 seconds for locked files.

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
