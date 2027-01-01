# Settings

Blink Code is set up in JSON files with comments. You can edit them yourself, use the pages named here, or ask Blink Code to do it: "Add my model server", "Always allow `npm test`", "Why was I asked?". It reads this text for that. It never sees your files, because keys may be in them: it says what it wants to set, you see the lines that go and come, and after your yes the program writes them. `/config undo` takes the last change back.

## Where they are

| What | File |
|---|---|
| Yours, for every project | `~/.config/blinkcode/settings.json`, on Windows `%APPDATA%\blinkcode\settings.json` |
| Yours, for this project | `.blinkcode/settings.local.json` in the project |
| Of the project, for everybody who works on it | `.blinkcode/settings.json` in the project |
| Your keys | `keys.json` beside your own `settings.json` |
| Your instructions for the agent | `AGENTS.md` beside your own `settings.json`, and `AGENTS.md` in a project |
| The company's | `managed.json`, which nobody here can change |

- **The nearer file wins:** the company's, then the command line, then yours for this project, the project's, and yours for every project. Lists of permission rules add up, and a refusal in any of them wins.
- **A project's file can't do everything.** It can't name a model server, and what it allows or runs waits until you trust it, with `/trust`.
- Files of Claude Code count too: `.claude/settings.json`, `.mcp.json`, `CLAUDE.md`, skills, agents and hooks. `"claudeFiles": false` in your own file switches that off. `/import` brings over what OpenCode and Codex are set up with.
- A wrong key or value is left out and the rest counts. `/status` names each one with its line, and shows where every setting comes from.
- `/config` lists the settings and changes one, such as `/config screen.theme=dark`.

## Your own model server

Any address that speaks Chat Completions works. This goes into your own `settings.json`, and only there:

```json
{
  "providers": {
    "mine": {
      "name": "My server",
      "baseUrl": "https://llm.example.com/v1",
      "apiKeyEnv": "MY_KEY",
      "models": { "qwen3": { "contextWindow": 32768 }, "quick": { "id": "org/quick-v2" } }
    }
  }
}
```

- **`mine`** is a name of your choice: letters, digits, `-` and `_`. Its models are then `mine:qwen3` and `mine:quick`.
- **`baseUrl`** goes up to `/v1`, without `/chat/completions`.
- **The key never goes into this file.** Either `apiKeyEnv` names the variable it is in, which has to be set where `blinkcode` is started. Or run `blinkcode login mine` once and paste it there; then leave `apiKeyEnv` out. A server without a key needs neither.
- **`models`** names those you want. Without it the server is asked which it has. `contextWindow` is how many tokens the model reads at once; 128,000 is assumed when nobody says. `id` is what the server calls a model for which you want a shorter name.
- **`protocol`** is for a server that doesn't speak Chat Completions: `responses` or `messages`. Without it such a server doesn't work.
- **To use it:** `/model mine:qwen3`, or `blinkcode --model mine:qwen3`. `"model": "mine:qwen3"` at the top of the file starts every new session with it.
- **To check it without cost:** `blinkcode models` in your own terminal lists the models of every provider, and says what is wrong.

Anthropic, OpenAI, OpenRouter, DeepSeek, Google and others need no entry: `blinkcode login openrouter` saves a key, and `openrouter:` stands before the model. Ollama, LM Studio, llama.cpp and vLLM on this computer are found by themselves, as `ollama:` and the name of the model.

## Models

- `/model` switches, and keeps the choice for new sessions. `/effort` says how hard the model thinks.
- `"planModel"` names another model for plan mode, and `"fallbackModels"` those to try when the first one isn't there.
- `"models": { "mine:qwen3": { "contextWindow": 32768, "maxOutputTokens": 8000 } }` holds for one model.
- `"zeroRetention": true` sends requests only where nothing of them is kept.

## Modes and permissions

Shift+Tab changes the mode, and so does `/mode`. `permissions.defaultMode` says with which one new sessions start.

| Mode | In the file | What it does |
|---|---|---|
| Ask first | `default` | Asks before it changes a file. Commands run in the sandbox |
| Accept edits | `accept-edits` | Changes files in the project. Asks for what is outside |
| Plan mode | `plan` | Changes nothing and proposes a plan |
| Auto mode | `auto` | Changes files in the project and may read elsewhere |
| Allowed only | `dont-ask` | Refuses whatever would be a question |
| Full access | `bypass` | Asks nothing. Only for a session that was started with it |

**Why was I asked?** The line "Why" in the question says it. Most often one of these:
- The command needs the network or a place outside the project, so it has to leave the sandbox.
- It changes a file that decides what runs, such as `.git`, `.blinkcode`, `.claude` or `.mcp.json`. That is a question in every mode but Full access, whatever a rule says.
- It destroys much, such as `git push --force`, or it can't be told beforehand what it does.
- It reads something personal outside the project, or a file with keys.
- The mode is Ask first, and it changes a file.

**Rules** take questions away, or put them there. `/permissions` shows them and changes them, and "don't ask again" in a question writes one.

```json
{
  "permissions": {
    "allow": ["Bash(npm test:*)", "Edit(src/**)", "WebFetch(domain:docs.rs)"],
    "ask": ["Bash(git push:*)"],
    "deny": ["Read(./secrets/**)", "mcp__github__delete_repo"]
  }
}
```

- `Bash(npm test:*)` is every command that begins with these words. `Edit(src/**)` is every file below `src`. `mcp__github__delete_repo` is one tool of the MCP server `github`.
- A refusal wins over a question, and that over a permission.
- `permissions.additionalDirectories` opens more folders as if they were the project, and `blinkcode --add-dir` does it for one session.

## The sandbox

Commands write in the project and in temporary folders, have no network, and can't read keys. [What it covers, and what not](sandbox.md).

- `sandbox.network.allowedDomains` opens addresses, such as `["registry.npmjs.org", "*.crates.io"]`.
- `sandbox.writable` opens more places for writing, and `sandbox.unreadable` closes some for reading.
- `"env": { "DATABASE_URL": "${DATABASE_URL}" }` hands a variable to commands that they don't get otherwise, because its name sounds like a secret. Only your own file can do that.

## MCP servers

`/mcp` shows them, adds one and signs in. In a shell: `blinkcode mcp add docs https://example.com/mcp`, or `blinkcode mcp add files -- npx -y some-server .`. In a file:

```json
{
  "mcpServers": {
    "docs": { "url": "https://example.com/mcp", "headers": { "Authorization": "Bearer ${DOCS_TOKEN}" } },
    "files": { "command": "npx", "args": ["-y", "some-server", "."] }
  }
}
```

`${DOCS_TOKEN}` is filled in from the environment, so no key stands in the file. The same goes into `.mcp.json` of a project for everybody. `"enabled": { "mcpServers": { "docs": "off" } }` switches one off. `blinkcode mcp import` takes them from other programs.

## Hooks

A hook runs a command of yours at a certain moment, in the format of Claude Code. `/hooks` shows when each one runs.

```json
{
  "hooks": {
    "PostToolUse": [{ "matcher": "Edit|Write", "hooks": [{ "type": "command", "command": "npx prettier --check ." }] }]
  }
}
```

Common moments are `PreToolUse` (before a call, and it can stop it), `PostToolUse`, `UserPromptSubmit`, `SessionStart`, `Stop` and `Notification`. The hook gets JSON on its input. Exit code 0 is fine, and 2 stops the call and tells the agent what the hook wrote to its error output. `"disableAllHooks": true` switches them off.

## Keys

`/keys` changes one: choose what it is for, and press the key. In `keys.json` a key stands before what it does: an action, any command, or `null` for nothing.

```json
{ "ctrl+e": "editor", "ctrl+k ctrl+t": "/theme dark", "ctrl+s": null }
```

The actions are `commands`, `mode`, `model`, `effort`, `agents`, `stop-agents`, `steps`, `view`, `read`, `editor`, `history`, `background`, `aside`, `new-line`, `take-back`, `redraw` and `pause`. Enter, Esc, Ctrl+C and Ctrl+D stay as they are. `?` in an empty prompt shows every key.

## The status line and the look

- `/statusline` chooses what stands under the prompt, or has a line written from your words. In the file: `"statusLine": { "parts": ["folder", "branch", "cost"] }`, or `"command"` with a command that prints the line. [What the command gets](status-line.schema.json).
- `/theme` changes the colors, and `/view` how much is shown. `screen.notify` says how you hear that a turn is over, `screen.reducedMotion` holds everything still, and `screen.fullScreen: false` leaves the session in the scrollback of your terminal.

## Skills, agents and instructions

- Skills are folders with a `SKILL.md` in `~/.config/blinkcode/skills`, `~/.claude/skills`, or `.blinkcode/skills` and `.claude/skills` of a project. `/skills` lists them, and `/name` starts one. `"enabled": { "skills": { "name": "off" } }` switches one off.
- Agents are files in the folders `agents` of the same places. `/agents` lists them.
- Plugins come with `blinkcode plugin install`.
- `AGENTS.md` and `CLAUDE.md` tell the agent how to work. `/init` writes the first one for a project.

## Money and limits

`/usage` shows what was spent. `budget.sessionUsd`, `budget.dayUsd` and `budget.monthUsd` are limits in dollars, and `--max-budget-usd` is one for a single run. `agents.parallel` says how many agents run at the same time.

## When something doesn't work

`blinkcode doctor` checks the installation, the settings, the network and the sign-in, and changes nothing. `/status` does the same in a session. `/login` signs in to Blink, and `blinkcode report` shows what a bug report would hold.
