# Blink Code

An open-source coding agent for your terminal, written in Rust. It is made for open models, and shows what each step costs and what it changed.

**This is an early preview.** It works, and it changes every week. Don't rely on it for something you can't undo.

```sh
npm install -g blinkcode
blinkcode
```

pnpm, Yarn and Bun work as well, and `npx blinkcode` starts it without installing. Nothing runs while it is installed. There are programs for macOS, Linux and Windows, each for x64 and ARM. The one for Linux needs no libraries, so it runs on Alpine and on old systems too.

**You have it as `@blinkdotnew/blinkcode`?** That name goes on working and gets the same versions. To change to the short one, run `npm uninstall -g @blinkdotnew/blinkcode` first: npm lets only one package have the command, and says `EEXIST` otherwise.

## Which models

Type `blinkcode`. The first start asks where the models should come from.

- **Blink's gateway:** many models with one balance, after `blinkcode login`. It needs a paid plan. A Free account can't use models through it yet.
- **Your own key** at Anthropic, OpenAI, OpenRouter, DeepSeek, Google, Moonshot, Z.ai and others: set the usual variable, such as `OPENROUTER_API_KEY`, and name a model: `blinkcode --model openrouter:<model>`.
- **A model on your computer** with Ollama, LM Studio, llama.cpp or vLLM: `blinkcode --model ollama:<model>`.
- **Your own model server,** or any other address that speaks Chat Completions, Responses or Anthropic's Messages.

### Your own model server

Write it into `~/.config/blinkcode/settings.json` (`%APPDATA%\blinkcode\settings.json` on Windows), or ask Blink Code to do it: "Add my model server https://llm.example.com/v1 with the model qwen3".

```json
{
  "providers": {
    "mine": {
      "baseUrl": "https://llm.example.com/v1",
      "protocol": "chat",
      "models": { "qwen3": { "contextWindow": 32768 } }
    }
  }
}
```

If the server wants a key, `blinkcode login mine` asks for it and keeps it in your system's keychain, never in this file. Then choose it with `/model mine:qwen3`, or start with `blinkcode --model mine:qwen3`. [All settings](docs/settings.md), with what else a server can need.

## What works today

- Sessions in the terminal, and single runs for scripts with `blinkcode -p "…"`.
- Reading, searching and editing files. `/diff` shows what changed, and `/undo` takes back a turn, also what its commands changed in the project.
- Commands in a sandbox that the system enforces, on macOS and Linux. They write only in the project and in temporary folders, can't read your keys, and have no network. One that needs more asks you first. [What it covers, and what not](docs/sandbox.md).
- **Commands on Windows, without a sandbox,** in the Bash of [Git for Windows](https://git-scm.com/download/win). Those that only read run at once. Every other one waits for your yes, unless a rule of yours allows it.
- **Rules for what may run,** `allow`, `ask` and `deny`, written as for Claude Code: `Bash(git status:*)`, `Read(./secrets/**)`. They stand under `permissions` in `~/.config/blinkcode/settings.json` (`%APPDATA%\blinkcode` on Windows), and those in `.claude/settings.json` count too. A refusal always wins. `/permissions` lists all of them, adds one and takes one away.
- Agents that work beside the main one, goals, and `blinkcode review` for a change.
- `AGENTS.md`, `CLAUDE.md`, skills, hooks, plugins and MCP servers, as you have them for other tools. What a project brings along runs only after your yes.
- Tokens and dollars on the screen all the time, and a limit with `--max-budget-usd`.
- `/model` changes the model in the middle of a session, also to one of another provider.
- Shortcuts of your own with `/keys`. With `--inline` the session stays in the scrollback of your terminal instead of taking the whole window.
- No telemetry, and no update installs itself.

## What doesn't work yet

- **Windows has no sandbox.** After your yes, a command there can do whatever you can.
- On Linux the sandbox needs [bubblewrap](https://github.com/containers/bubblewrap) 0.5 or newer. Ubuntu also needs [three commands](scripts/dev/allow-sandbox.sh) that allow it. Without a sandbox, commands that only read run at once, and each other one waits for your yes or a rule.
- There is no Homebrew formula and no installer. The programs for macOS are not signed with an Apple account. npm installs them without a question from the system.
- There are no extensions for editors.

`blinkcode doctor` says what is missing on your computer, and `blinkcode report` shows all that a bug report would hold before you send it. [What changed](CHANGELOG.md).

## License

[Apache-2.0](LICENSE)
