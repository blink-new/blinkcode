---
title: Move from Claude Code to Blink Code
description: Use your Claude Code setup in Blink Code. It reads your CLAUDE.md, skills, subagents, commands, hooks and permission rules as they are, and works with any model.
sidebar:
  label: Move from Claude Code
---

There is nothing to convert. Start Blink Code in the same folder:

```sh
npm install -g blinkcode
cd my-app
blinkcode
```

Claude Code stays as it is, and you can use both.

## What works at once

| You have | Blink Code |
|---|---|
| `CLAUDE.md`, yours and the project's | Reads it |
| Skills, commands and subagents in `.claude` | Uses them |
| Permission rules in `.claude/settings.json` | Follows them |
| Hooks | Runs them |
| `.mcp.json` | Uses its servers |

What comes with a project, such as its hooks and servers, waits until you trust the project.

## What you bring over

**Your own MCP servers:** run `blinkcode mcp import`, or type `/mcp`, and choose.

**Your model:** [connect one](models.md). For Claude with your own API key, run `blinkcode login anthropic`.

## Go on with a conversation

List the conversations Claude Code has had in this folder:

```sh
blinkcode sessions list --from claude-code
```

Close the one you want there, and open it here by its ID or its title:

```sh
blinkcode --resume "Fix the login test"
```

You see it as it was. Nothing is sent until you write something, and the conversation in Claude Code stays as it is. A plain `blinkcode` is always a new chat.

## The same keys and commands

`/model`, `/resume`, `/compact`, `/mcp`, `/permissions`, `/init` and `/review` are there. Shift+Tab changes the mode, `@` adds a file, `!` runs a command of yours, and Esc twice goes back.

In scripts, `blinkcode -p "…"` takes the same prompt.

## What is different

- **Any model.** Change it with `/model`, even in the middle of a job.
- **The sandbox is on** from the start, on macOS and Linux.
- **`/undo` also brings back files that a command changed or deleted** in your project.

Something you miss? [Tell us](https://github.com/blink-new/blinkcode/issues/new/choose).
