# Blink Code

An open-source coding agent for your terminal, written in Rust. It is made for open models, and shows what each step costs and what it changed.

**This is an early preview.** It works, and it changes every week. Don't rely on it for something you can't undo.

```sh
npm install -g @blinkdotnew/blinkcode
blinkcode
```

pnpm, Yarn and Bun work as well, and `npx @blinkdotnew/blinkcode` starts it without installing. Nothing runs while it is installed. There are programs for macOS, Linux and Windows, each for x64 and ARM. The one for Linux needs no libraries, so it runs on Alpine and on old systems too.

## Which models

- **Blink's gateway:** many models with one balance, after `blinkcode login`. It needs a paid plan. A Free account can't use models through it yet.
- **Your own key** at Anthropic, OpenAI, OpenRouter, DeepSeek, Google, Moonshot, Z.ai and others: set the usual variable, such as `OPENROUTER_API_KEY`, and name a model: `blinkcode --model openrouter:<model>`.
- **A model on your computer** with Ollama, LM Studio, llama.cpp or vLLM: `blinkcode --model ollama:<model>`.
- **Any address** that speaks Chat Completions, Responses or Anthropic's Messages, in `~/.config/blinkcode/settings.json`:

  ```json
  { "providers": { "work": { "baseUrl": "https://llm.example.com/v1", "protocol": "chat", "apiKeyEnv": "WORK_KEY" } } }
  ```

  Then `blinkcode --model work:<model>`.

## What works today

- Sessions in the terminal, and single runs for scripts with `blinkcode -p "…"`.
- Reading, searching and editing files. `/undo` takes back a turn, also what its commands changed in the project.
- Commands in a sandbox that the system enforces, on macOS and Linux. They write only in the project and in temporary folders, can't read your keys, and have no network. One that needs more asks you first. [What it covers, and what not](docs/sandbox.md).
- Agents that work beside the main one, goals, and `blinkcode review` for a change.
- `AGENTS.md`, `CLAUDE.md`, skills, hooks, plugins and MCP servers, as you have them for other tools. What a project brings along runs only after your yes.
- Tokens and dollars on the screen all the time, and a limit with `--max-budget-usd`.
- No telemetry, and no update installs itself.

## What doesn't work yet

- **On Windows it runs no commands yet.** It reads and edits files there, and says which command is left for you to run.
- **Two gaps are known, and 0.1.1 is to close them.** A command in the background can swap a file for a link while the agent reads it, and the agent then reads a file from elsewhere. And a key that you press while the program stands still can answer a question that appears in that moment.
- On Linux the sandbox needs [bubblewrap](https://github.com/containers/bubblewrap) 0.5 or newer. Ubuntu also needs [three commands](scripts/dev/allow-sandbox.sh) that allow it. Without a sandbox, each command waits for your yes.
- A session stays with the provider it began with.
- There is no Homebrew formula and no installer. The programs for macOS are not signed with an Apple account. npm installs them without a question from the system.
- There are no extensions for editors.

`blinkcode doctor` says what is missing on your computer, and `blinkcode report` shows all that a bug report would hold before you send it. [What changed](CHANGELOG.md).

## License

[Apache-2.0](LICENSE)
