---
title: Blink Code settings
description: Where Blink Code keeps its settings, which file wins, and the settings people use most, with examples for models, permissions, the sandbox and spending limits.
sidebar:
  label: Settings
---

Settings are JSON files. You can also change many of them in a session: `/model`, `/theme`, `/permissions` and `/mcp` write them for you.

## Where they are

| File | For |
|---|---|
| `~/.config/blinkcode/settings.json` | You, in all projects. On Windows `%APPDATA%\blinkcode\settings.json` |
| `.blinkcode/settings.json` | Everybody in this project. Commit it |
| `.blinkcode/settings.local.json` | You, in this project. Don't commit it |

When they say something different, `settings.local.json` counts more than the project's file, and that more than yours. Options on the command line count more than all three. Rules under `deny` add up, and none of them is lost.

A project's file can't add a provider or a key. What could run something, such as a hook or an MCP server, waits until you trust the project.

## An example

```json
{
  "$schema": "https://raw.githubusercontent.com/blink-new/blinkcode/main/docs/settings.schema.json",
  "effort": "high",
  "permissions": {
    "allow": ["Bash(git push:*)"],
    "deny": ["Read(./secrets/**)"]
  },
  "budget": {
    "sessionUsd": 5
  },
  "screen": {
    "cost": true
  }
}
```

With the line `$schema` your editor completes the names and explains them.

## The ones people use most

| Setting | What it does |
|---|---|
| `model` | The model a new session starts with |
| `planModel` | Another model for plan mode |
| `effort` | How hard the model thinks: `low`, `medium`, `high` and more |
| `permissions` | [What it may do without asking](permissions.md) |
| `permissions.defaultMode` | The mode a session starts in, such as `plan` |
| `providers` | [Your own model servers](models.md) |
| `mcpServers` | [MCP servers](mcp.md) |
| `hooks` | Your commands that run at certain moments, such as after each edit |
| `sandbox.writable` | More folders that commands may change |
| `sandbox.unreadable` | Files and folders that commands can't read |
| `screen.theme` | The colors |
| `screen.notify` | How it tells you that it is done: `bell`, `desktop` or `off` |

[Every setting](https://github.com/blink-new/blinkcode/blob/main/docs/settings.schema.json)

## Is it right?

```sh
blinkcode doctor
```

It names a file with a mistake, and the line.
