---
title: Get started with Blink Code
description: Install Blink Code, the open-source AI coding agent for your terminal, connect a model, and make your first change. Works with Claude, GPT, Gemini, DeepSeek and local models.
sidebar:
  label: Get started
---

Blink Code is an open-source AI coding agent that runs in your terminal. It reads your code, edits files, runs commands and checks its own work. It works with the model you choose.

This page takes you from nothing to your first change.

## 1. Install it

```sh
npm install -g blinkcode
```

You need [Node.js](https://nodejs.org) 16 or newer. It runs on macOS, Linux and Windows.

To try it without installing, run `npx blinkcode`.

## 2. Start it in your project

```sh
cd my-app
blinkcode
```

The first time, it asks where your models come from:

| Choose | When you have |
|---|---|
| **Sign in with Blink** | A paid [Blink plan](https://blink.new/pricing). One account for every model |
| **Use my own API key** | A key from Anthropic, OpenAI, Google, OpenRouter or another provider. Paste it here |
| **Run a model on this computer** | Ollama or LM Studio, already running |

You can change it at any time with `/model`.

Then you are ready:

![The start of Blink Code: its name in large letters, the model, the folder, and a field for the first request.](../../.github/readme/start-dark.png)

## 3. Ask for something

Write what you want, as you would to a colleague, and press Enter. Good first questions:

```text
What is in this project?
Explain how login works
Fix the failing test
```

Type `@` to point at a file.

## 4. Say yes or no

Blink Code changes files in your project and runs your tests without asking. You can take all of that back.

It asks before a command that reaches further, such as `git push` or `npm install`. You see the command and the reason. Then you choose yes or no.

![Blink Code asks before it pushes to Git. The choices are yes once, yes without asking again in this project, no, and no with what to do instead.](../../.github/readme/approve-dark.png)

On Windows it asks before every command that changes something.

Press Shift+Tab to give it more or less freedom:

| Mode | What it does |
|---|---|
| **Accept edits** | Changes your project, and asks about the rest. This is how you usually start |
| **Plan mode** | Reads your code and writes a plan. Changes nothing until you say yes |
| **Auto mode** | Another model answers the questions, and asks you when it isn't sure |
| **Ask first** | Asks before each change |

[More about permissions](permissions.md)

## 5. Look at the result, or take it back

- `/diff` shows what changed.
- `/undo` takes back the last turn, including files that a command changed or deleted in your project.

What a command did outside your project, such as `git push`, can't be taken back.

## Useful from the first day

| Type | To |
|---|---|
| `/` | See all commands |
| `?` | See all keys |
| `/model` | Use another model, even in the middle of a job |
| `/resume` | Go on with an earlier session |
| Esc | Stop what it is doing |
| `/quit` | Leave |

## When something doesn't work

```sh
blinkcode doctor
```

It checks your computer and says what to do about each problem. If that doesn't help, [ask in Discussions](https://github.com/blink-new/blinkcode/discussions/categories/q-a) or [report a bug](https://github.com/blink-new/blinkcode/issues/new/choose).

Blink Code is an early preview with a new version every few days. Here is [what doesn't work yet](https://github.com/blink-new/blinkcode/blob/main/docs/start.md#what-doesnt-work-yet).
