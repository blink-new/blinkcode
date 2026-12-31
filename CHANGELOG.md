# Changelog

All notable changes of Blink Code, for the people who use it. The form is that of [Keep a Changelog](https://keepachangelog.com/en/1.1.0/). A version is published when it reaches `main`, and only with a section of its own here.

## [Unreleased]

### Added

- `!` in an empty prompt runs a command of your own. The agent sees the command and its output with your next prompt. Tab completes it, and Ctrl+B lets it go on in the background.
- Several questions of the agent are one form: go back and forth, choose or write, and send all answers together.
- The mouse: click whatever a key can choose, and mark text to copy it as it was written. `screen.mouse: false` leaves the mouse to the terminal.
- What you paste is marked as somebody else's words, so nothing in it can count as your yes.
- `/mcp` shows your servers: what each one runs, its tools and its state. Let one in, switch it off, sign in, or start it again.
- Themes of your own in `~/.config/blinkcode/themes`, and those you have for OpenCode as they are.
- `/statusline` builds the line under the prompt from ready parts, or has the agent write a script for it.
- Attached pictures are drawn in terminals that can, such as kitty and Ghostty.
- The key files of Claude Code and OpenCode work as `keys.json`, copied or as a link.
- `/view` and Alt+O: see every call as a row, the whole output of each, or only the prompts and what came of them.
- Alt+S shows the steps of the work above the prompt, and Alt+X, pressed twice, stops all agents.
- A prompt that you put aside with Ctrl+S is still there after a restart, with its pictures.
- Skills can be completed in the middle of a prompt: `run the tests, then /com` and Tab.
- The line under the prompt names the pull request of your branch and how its checks stand, when `gh` is installed.

### Fixed

- A key that was pressed before a question was on your screen never answers it, also on a line that hangs.
- With `--plain`, pasted lines are one prompt. Before, each line was one, and a line with `/exit` or `yes` in it had an effect.
- An effort that is chosen right after the first start is shown.
- Enter during a countdown to the next try makes that try at once, also when something was typed and deleted.
- A prompt and a setting are kept also when you leave right after them.
- When the program is ended from outside, it says how to come back to the session.
- `--inline`: over a slow line rows no longer come twice after the window got another size, and after Ctrl+Z the prompt stands below what the shell has printed.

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
