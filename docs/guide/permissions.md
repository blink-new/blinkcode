---
title: Permissions and modes in Blink Code
description: Decide what Blink Code may do without asking. The four modes, rules for commands and files, and how the sandbox and undo protect your project.
sidebar:
  label: Permissions and modes
---

Blink Code works in your project by itself, and asks before anything that reaches further. You can give it more freedom, or less.

## Change the mode

Press Shift+Tab. The mode stands below the field you write in.

| Mode | What it does | Good for |
|---|---|---|
| **Accept edits** | Changes your project, and asks about the rest | Most work |
| **Plan mode** | Reads and writes a plan. Changes nothing until you say yes | Large changes |
| **Auto mode** | Another model answers the questions, and asks you when it isn't sure | Long jobs |
| **Ask first** | Asks before each change | Code you have to be careful with |

You usually start in Accept edits. You start in Ask first where there is no sandbox, in your home folder, and as long as something in the project waits for your trust.

To start in a mode of your choice:

```sh
blinkcode --permission-mode plan
```

## Answer a question

You see the command and why it asks. Press Enter for the marked answer, or type its number.

**Yes, and don't ask again** writes a rule for this project, so the same kind of command runs next time.

## Write your own rules

Rules stand in `~/.config/blinkcode/settings.json` for all your projects, or in `.blinkcode/settings.json` for one:

```json
{
  "permissions": {
    "allow": ["Bash(git push:*)"],
    "ask": ["Edit(package.json)"],
    "deny": ["Read(./secrets/**)"]
  }
}
```

| List | What happens |
|---|---|
| `allow` | It runs without a question |
| `ask` | You are always asked |
| `deny` | It is refused |

`deny` wins over `ask`, and `ask` wins over `allow`.

| Rule | It is about |
|---|---|
| `Bash(npm run test:*)` | Commands that begin with these words |
| `Read(./secrets/**)` | Reading these files |
| `Edit(src/**)` | Changing these files |
| `WebFetch(domain:example.com)` | Opening pages of this site |
| `mcp__github__*` | All tools of the MCP server `github` |

They are written as in Claude Code, and the ones in `.claude/settings.json` count too. `/permissions` shows all rules, and where each one comes from.

## The sandbox

On macOS and Linux the system itself holds commands to your project. They have no network unless you allow it. On Linux this needs [bubblewrap](https://github.com/containers/bubblewrap), and `blinkcode doctor` says when it is missing.

Windows has no sandbox yet. There, Blink Code asks before every command that changes something.

[What the sandbox covers, and what not](https://github.com/blink-new/blinkcode/blob/main/docs/sandbox.md)

## Full access

```sh
blinkcode --permission-mode full-access
```

It asks almost nothing, like Claude Code's bypass mode. Commands can use the network, and change files outside your project.

Your `deny` and `ask` rules still count, and it still asks before a command deletes your home folder or the whole project. It's made for a container or a machine you can set up again.
