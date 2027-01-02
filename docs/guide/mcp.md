---
title: Connect MCP servers to Blink Code
description: Add MCP servers to Blink Code, such as GitHub, Figma, Playwright or your own. One command to add one, and how to take over those you have in Claude Code, Codex or Cursor.
sidebar:
  label: MCP servers
---

An MCP server gives Blink Code more tools: your issues, your designs, a browser, a database.

## Add one

A server with an address:

```sh
blinkcode mcp add docs https://mcp.example.com/mcp
```

A server that runs on your computer:

```sh
blinkcode mcp add files -- npx -y @modelcontextprotocol/server-filesystem .
```

`docs` and `files` are names of your choice. Then look whether it works:

```sh
blinkcode mcp list
```

If a server wants you to sign in, run `blinkcode mcp login <name>`.

## Take over the ones you have

```sh
blinkcode mcp import
```

It finds the servers of Claude Code, Claude Desktop, Codex, Cursor and other tools. You choose which ones to bring. The other tools stay as they are.

In a session, `/mcp` does the same. It also shows each server with its tools, and switches one off.

## Choose who has it

| Option | Who has the server |
|---|---|
| none | You, in this project |
| `--scope user` | You, in all your projects |
| `--scope project` | Everybody who works on this project |

With `--scope project` it stands in `.blinkcode/settings.json`, which you commit. Blink Code also reads a `.mcp.json`. A server that comes with a project starts only after you trust the project.

## Keys

Don't write a key into a file that others read. Name a variable instead:

```sh
blinkcode mcp add tickets https://mcp.example.com/mcp --header 'Authorization: Bearer ${TICKETS_KEY}'
```

## Say what a server may do

Each tool has the name `mcp__<server>__<tool>`. Use it in [your rules](permissions.md):

```json
{
  "permissions": {
    "allow": ["mcp__docs__*"],
    "deny": ["mcp__files__delete_file"]
  }
}
```

[Servers we have tried](https://github.com/blink-new/blinkcode/blob/main/docs/mcp-servers.md)
