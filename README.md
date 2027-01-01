<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/blink-new/blinkcode/main/.github/readme/wordmark-dark.svg">
    <img src="https://raw.githubusercontent.com/blink-new/blinkcode/main/.github/readme/wordmark-light.svg" width="480" alt="Blink Code">
  </picture>
</p>

<h3 align="center">The coding agent that picks up where the last one stopped</h3>

<p align="center">
  An open-source agent for your terminal that works with the model you choose.<br>
  Start something new, or run <code>blinkcode</code> in the folder where Claude Code, Codex or OpenCode stopped.
</p>

```sh
npm install -g blinkcode
blinkcode
```

<picture>
  <source media="(max-width: 600px) and (prefers-color-scheme:dark)" srcset="https://raw.githubusercontent.com/blink-new/blinkcode/main/.github/readme/keep-going-dark-phone.webp">
  <source media="(max-width: 600px)" srcset="https://raw.githubusercontent.com/blink-new/blinkcode/main/.github/readme/keep-going-light-phone.webp">
  <source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/blink-new/blinkcode/main/.github/readme/keep-going-dark.webp">
  <img src="https://raw.githubusercontent.com/blink-new/blinkcode/main/.github/readme/keep-going-light.webp" width="100%" alt="Blink Code says: Claude Code stopped here 5 minutes ago, at its usage limit. It shows the task, the changed file and the failing test. After Enter it fixes one line, runs the tests, and all of them pass.">
</picture>

It reads the session the other agent saved on your computer: the task, the changed files, the failing test. Press Enter and it continues. Nothing from that session is sent until you do.

## Undo a whole turn, deleted files too

`/undo` restores every file in your project that a turn edited, and every file its commands changed or deleted.

Try it on a copy of your project. You pick how to destroy it, and Blink Code brings it back and compares every file. No account, no API key, no global install:

```sh
npx blinkcode dare
```

<picture>
  <source media="(max-width: 600px) and (prefers-color-scheme:dark)" srcset="https://raw.githubusercontent.com/blink-new/blinkcode/main/.github/readme/dare-dark-phone.webp">
  <source media="(max-width: 600px)" srcset="https://raw.githubusercontent.com/blink-new/blinkcode/main/.github/readme/dare-light-phone.webp">
  <source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/blink-new/blinkcode/main/.github/readme/dare-dark.webp">
  <img src="https://raw.githubusercontent.com/blink-new/blinkcode/main/.github/readme/dare-light.webp" width="100%" alt="blinkcode dare runs rm -rf on a copy of a project: 244 files deleted. Then 244 files are back, compared byte by byte, all as before.">
</picture>

## Switch models in the middle of a job

Type `/model` and the conversation goes on with another one. Use your own API key, a model on your computer, or one Blink account for more than 300 models.

<picture>
  <source media="(max-width: 600px) and (prefers-color-scheme:dark)" srcset="https://raw.githubusercontent.com/blink-new/blinkcode/main/.github/readme/models-dark-phone.webp">
  <source media="(max-width: 600px)" srcset="https://raw.githubusercontent.com/blink-new/blinkcode/main/.github/readme/models-light-phone.webp">
  <source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/blink-new/blinkcode/main/.github/readme/models-dark.webp">
  <img src="https://raw.githubusercontent.com/blink-new/blinkcode/main/.github/readme/models-light.webp" width="100%" alt="The list of models in Blink Code, among them DeepSeek V4.1 Flash, Kimi K3.2 Flash, GLM 5.4, Claude Opus 5.6, Claude Sonnet 5.6, GPT-6.3 Astra, Gemini 4 Neon and GPT-6 Luna, and 318 others. Somebody types opus and switches to Claude Opus 5.6.">
</picture>

## Your setup comes along

`CLAUDE.md`, `AGENTS.md`, skills, hooks and permission rules are read where they are, with nothing to convert. MCP servers from Claude Code, Codex, Cursor, Gemini CLI and OpenCode show up in one list, and you pick the ones you want.

<picture>
  <source media="(max-width: 600px) and (prefers-color-scheme:dark)" srcset="https://raw.githubusercontent.com/blink-new/blinkcode/main/.github/readme/setup-dark-phone.webp">
  <source media="(max-width: 600px)" srcset="https://raw.githubusercontent.com/blink-new/blinkcode/main/.github/readme/setup-light-phone.webp">
  <source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/blink-new/blinkcode/main/.github/readme/setup-dark.webp">
  <img src="https://raw.githubusercontent.com/blink-new/blinkcode/main/.github/readme/setup-light.webp" width="100%" alt="MCP servers found in Claude Code, Codex, Cursor, Gemini CLI and OpenCode: context7, github, linear, playwright, sentry, notion, figma, cloudflare and stripe.">
</picture>

## Questions

**Do I need a Blink account?** No. Use your own API key or a local model and you never sign in.

**Which keys work?** Anthropic, OpenAI, OpenRouter, Google, DeepSeek, Moonshot, Z.ai and more. Ollama, LM Studio, llama.cpp, vLLM and your own server work too. A Claude or ChatGPT subscription doesn't: it takes an API key. [How to connect them](https://github.com/blink-new/blinkcode/blob/main/docs/start.md#models)

**What does it cost?** Blink Code is free. You pay your model provider, or Blink for a paid plan if you use its models. Local models cost nothing. `--max-budget-usd` stops a run at the limit you set.

**What leaves my computer?** Your prompts and whatever the agent reads to answer them. They go to your model's provider, through Blink's server only if you use a Blink account. There is no telemetry.

**Will it touch my Claude Code setup?** It reads those files and never writes to them. Its own settings are in `~/.config/blinkcode`.

**Is it safe to let it run?** On macOS, and on Linux with [bubblewrap](https://github.com/containers/bubblewrap), commands run in a sandbox: they can write only in your project and temporary folders, can't read places such as `~/.ssh` and `~/.aws`, and have no network. Anything beyond that needs your approval, unless you turn on full access. [What the sandbox does and doesn't cover](https://github.com/blink-new/blinkcode/blob/main/docs/sandbox.md)

**Does it run on Windows?** Yes. There is no sandbox on Windows, so every command that does more than read needs your approval.

**How do I remove it?** `blinkcode uninstall`. It lists what it will remove and asks first.

**Who makes it?** [Blink](https://blink.new). It's an early preview, with a new version every few days. See [what changed](https://github.com/blink-new/blinkcode/blob/main/CHANGELOG.md) and [what doesn't work yet](https://github.com/blink-new/blinkcode/blob/main/docs/start.md#what-doesnt-work-yet).

## Get started

```sh
npm install -g blinkcode
blinkcode
```

Runs on macOS, Linux and Windows with Node.js 16 or newer. On the first start you choose where your models come from.

If it finished a job for you, a star helps the next person find it.

[Getting started](https://github.com/blink-new/blinkcode/blob/main/docs/start.md) · [Models](https://github.com/blink-new/blinkcode/blob/main/docs/models.md) · [Report a bug](https://github.com/blink-new/blinkcode/issues) · [Contribute](https://github.com/blink-new/blinkcode/blob/main/CONTRIBUTING.md) · [Apache-2.0](https://github.com/blink-new/blinkcode/blob/main/LICENSE)

<sub>Installed it as `@blinkdotnew/blinkcode`? Run `npm uninstall -g @blinkdotnew/blinkcode` first, since npm lets only one package own the command.</sub>
