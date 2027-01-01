<p align="center">
  <a href="https://github.com/blink-new/blinkcode">
    <picture>
      <source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/blink-new/blinkcode/main/.github/readme/wordmark-dark.svg">
      <img src="https://raw.githubusercontent.com/blink-new/blinkcode/main/.github/readme/wordmark-light.svg" width="480" alt="Blink Code, the open-source AI coding agent for your terminal">
    </picture>
  </a>
</p>

<h3 align="center">Code with any model.</h3>

<p align="center">The open-source AI coding agent for your terminal.</p>

<p align="center">
  <a href="#install"><strong>Install</strong></a> ·
  <a href="#features"><strong>Features</strong></a> ·
  <a href="#models"><strong>Models</strong></a> ·
  <a href="https://github.com/blink-new/blinkcode/blob/main/docs/start.md"><strong>Docs</strong></a> ·
  <a href="https://github.com/blink-new/blinkcode/discussions"><strong>Discussions</strong></a>
</p>

<p align="center">
  <a href="https://github.com/blink-new/blinkcode/stargazers"><img src="https://img.shields.io/github/stars/blink-new/blinkcode?style=flat-square&logo=github&label=stars&color=4074FF" alt="GitHub stars"></a>
  <a href="https://www.npmjs.com/package/blinkcode"><img src="https://img.shields.io/npm/v/blinkcode?style=flat-square&label=npm&color=4074FF" alt="npm version"></a>
  <a href="https://github.com/blink-new/blinkcode/blob/main/LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-4074FF?style=flat-square" alt="License: Apache 2.0"></a>
  <img src="https://img.shields.io/badge/macOS%20%7C%20Linux%20%7C%20Windows-4074FF?style=flat-square" alt="Runs on macOS, Linux and Windows">
</p>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/blink-new/blinkcode/main/.github/readme/hero-dark.png">
  <img src="https://raw.githubusercontent.com/blink-new/blinkcode/main/.github/readme/hero-light.png" width="100%" alt="Blink Code in a terminal. Asked to add a dark mode toggle to the settings page, it edits one file, runs the tests, and they pass.">
</picture>

Blink Code is an open-source AI coding agent that runs in your terminal. It reads your codebase, edits files, runs commands and checks its own work. Use it with Claude, GPT, Gemini, DeepSeek, Kimi, GLM or a model on your own computer.

## Install

```sh
npm install -g blinkcode
```

Or try it without installing: `npx blinkcode`. Needs Node.js 16 or newer.

## Quick start

Open your project and start Blink Code:

```sh
cd my-app
blinkcode
```

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/blink-new/blinkcode/main/.github/readme/start-dark.png">
  <img src="https://raw.githubusercontent.com/blink-new/blinkcode/main/.github/readme/start-light.png" width="100%" alt="The start of Blink Code: its name in large letters, the model, the folder, and a field for the first request.">
</picture>

On the first start you choose where your models come from:

- **Your own API key:** paste it, or run `blinkcode login anthropic` (or `openai`, `google`, `openrouter` and others).
- **A model on your computer:** Ollama, LM Studio, llama.cpp and vLLM.
- **Blink:** sign in, and use more than 300 models with one account.

Then ask for something:

- "Explain how login works in this project"
- "Add a dark mode toggle to the settings page"
- "Fix the failing test"
- "Review my changes before I commit"

## Features

### Use any model

Type `/model` and pick one. You can switch in the middle of a job.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/blink-new/blinkcode/main/.github/readme/models-dark.png">
  <img src="https://raw.githubusercontent.com/blink-new/blinkcode/main/.github/readme/models-light.png" width="100%" alt="The list of models in Blink Code, with Claude, GPT, Gemini, DeepSeek and Kimi.">
</picture>

### Plan first

In plan mode it reads your code and writes a plan. Nothing changes until you say yes.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/blink-new/blinkcode/main/.github/readme/plan-dark.png">
  <img src="https://raw.githubusercontent.com/blink-new/blinkcode/main/.github/readme/plan-light.png" width="100%" alt="A plan of three steps for a dark mode toggle, and the question whether to go on with it.">
</picture>

### You approve what runs

It asks before commands that change something. Press `shift+tab` to give it more or less freedom.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/blink-new/blinkcode/main/.github/readme/approve-dark.png">
  <img src="https://raw.githubusercontent.com/blink-new/blinkcode/main/.github/readme/approve-light.png" width="100%" alt="Blink Code asks before it pushes to Git. The choices are to run it once, to stop asking for git push in this project, no, and no with what to do instead.">
</picture>

### Connect your tools with MCP

GitHub, Figma, Playwright, Sentry and any other MCP server. Type `/mcp` to see them.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/blink-new/blinkcode/main/.github/readme/mcp-dark.png">
  <img src="https://raw.githubusercontent.com/blink-new/blinkcode/main/.github/readme/mcp-light.png" width="100%" alt="The MCP servers in Blink Code: Chrome DevTools, Context7, Figma, GitHub, Playwright and Sentry, all connected.">
</picture>

### And everything else you expect

<table>
<tr><td><b>Diffs</b></td><td>Every change is shown as a diff. It runs your tests and tells you if they pass.</td></tr>
<tr><td><b>Undo</b></td><td><code>/undo</code> takes back a whole turn, including files that a command changed or deleted.</td></tr>
<tr><td><b>Sandbox</b></td><td>On macOS and Linux, commands write only in your project, can't read places like <code>~/.ssh</code> and <code>~/.aws</code>, and have no network unless you allow it.</td></tr>
<tr><td><b>Project instructions</b></td><td>It reads your <code>AGENTS.md</code> and <code>CLAUDE.md</code>.</td></tr>
<tr><td><b>Skills, plugins, hooks</b></td><td>It reads them from the same folders as Claude Code, and has its own.</td></tr>
<tr><td><b>Subagents</b></td><td>Several agents can work on one job at the same time.</td></tr>
<tr><td><b>Sessions</b></td><td>Close your terminal, then pick up where you left off with <code>/resume</code>.</td></tr>
<tr><td><b>Images and files</b></td><td>Paste a screenshot, or type <code>@</code> to add a file.</td></tr>
<tr><td><b>Scripts and CI</b></td><td><code>blinkcode -p "fix the lint errors"</code> runs in scripts and GitHub Actions, and can print JSON.</td></tr>
</table>

## Models

| Where | How |
|---|---|
| **Your own API key** | Anthropic, OpenAI, Google Gemini, DeepSeek, Moonshot (Kimi), Z.ai (GLM), OpenRouter and more |
| **Your company's cloud** | Amazon Bedrock, Google Vertex AI, Microsoft Foundry |
| **Your own computer** | Ollama, LM Studio, llama.cpp, vLLM |
| **Your own server** | Any address that speaks the OpenAI or Anthropic API |
| **Blink** | More than 300 models with one account, on a paid [Blink](https://blink.new) plan |

[How to connect each one](https://github.com/blink-new/blinkcode/blob/main/docs/start.md#models)

## How it compares

| | Blink<br>Code | Claude<br>Code | Codex | Open<br>Code |
|---|:-:|:-:|:-:|:-:|
| Open source | ✓ | – | ✓ | ✓ |
| Any model | ✓ | – | partly | ✓ |
| Local models | ✓ | – | ✓ | ✓ |
| Sandbox | ✓ ¹ | opt-in | ✓ | – |
| Undo commands | ✓ | partly | – | ✓ ² |
| Reads `CLAUDE.md` | ✓ | ✓ | opt-in | ✓ |

<sub>¹ macOS and Linux. Codex has one on Windows, too. ² In Git projects. From each project's documentation, January 1, 2027. [Something wrong?](https://github.com/blink-new/blinkcode/issues/new/choose)</sub>

## Coming from Claude Code, Codex or OpenCode?

Run `blinkcode` in the same folder. It finds your MCP servers and settings, and you choose what to bring. It can also continue a session you started there. Your old setup stays as it is.

## For teams

- **Open source:** Apache-2.0, written in Rust, and the whole agent is in this repository.
- **No telemetry:** prompts go to the model provider you choose. There is no Blink server in between unless you use a Blink account.
- **Your own cloud or gateway:** Amazon Bedrock, Google Vertex AI, Microsoft Foundry, or any address of your own.
- **Company rules:** one [managed file](https://github.com/blink-new/blinkcode/blob/main/docs/spec.md) decides which models, commands and servers are allowed. Your device management can deliver it.
- **Spending limits:** `--max-budget-usd` stops a run before it costs more.

## FAQ

**Is Blink Code free?**
Yes. You pay only for the model: through your own API key or a Blink plan. Local models cost nothing.

**Do I need an account?**
No. With your own key or a local model you never sign in.

**Is it an open-source alternative to Claude Code?**
Yes. It works in the terminal the same way, reads your `CLAUDE.md`, skills, hooks and plugins, and runs with any model.

**Can I use my Claude or ChatGPT subscription?**
No. It takes an API key.

**Does it run on Windows?**
Yes. There is no sandbox on Windows yet, so it asks you before every command that changes something.

**Is it ready for daily work?**
It's an early preview and gets better every week. See [what doesn't work yet](https://github.com/blink-new/blinkcode/blob/main/docs/start.md#what-doesnt-work-yet).

## Documentation

- [Getting started](https://github.com/blink-new/blinkcode/blob/main/docs/start.md)
- [Models](https://github.com/blink-new/blinkcode/blob/main/docs/models.md)
- [MCP servers](https://github.com/blink-new/blinkcode/blob/main/docs/mcp-servers.md)
- [Sandbox](https://github.com/blink-new/blinkcode/blob/main/docs/sandbox.md)
- [Changelog](https://github.com/blink-new/blinkcode/blob/main/CHANGELOG.md)

## Contributing

Bug reports, ideas and pull requests are welcome. Start with [CONTRIBUTING.md](https://github.com/blink-new/blinkcode/blob/main/CONTRIBUTING.md), [report a bug](https://github.com/blink-new/blinkcode/issues/new/choose) or ask in [Discussions](https://github.com/blink-new/blinkcode/discussions).

If Blink Code helps you, [give it a star](https://github.com/blink-new/blinkcode). That's how other developers find it.

## License

[Apache-2.0](https://github.com/blink-new/blinkcode/blob/main/LICENSE). Made by [Blink](https://blink.new).

<sub>Installed it as `@blinkdotnew/blinkcode`? Run `npm uninstall -g @blinkdotnew/blinkcode` first, since npm lets only one package own the command.</sub>
