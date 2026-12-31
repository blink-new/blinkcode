# Changelog

All notable changes of Blink Code, for the people who use it. The form is that of [Keep a Changelog](https://keepachangelog.com/en/1.1.0/). A version is published when it reaches `main`, and only with a section of its own here.

## [Unreleased]

### Security

- Where a company lets only its own rules allow anything (`companyRulesOnly`), a "don't ask again" and the yes of a person's, a project's or a plugin's hook no longer count. Until now they let such a call run without a question.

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
