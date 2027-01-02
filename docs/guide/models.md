---
title: Use any model in Blink Code
description: Connect Claude, GPT, Gemini, DeepSeek, Kimi, GLM or a local model to Blink Code. With your own API key, Ollama, your company's server or a Blink account.
sidebar:
  label: Models
---

Blink Code works with the model you choose. You can connect several providers, and change the model in the middle of a job.

## Change the model

Type `/model` and pick one. Start typing to search.

Your choice is remembered for new sessions. To choose one for a single run:

```sh
blinkcode --model openrouter:<model>
```

The part before the colon is the provider. The part behind it is the name the provider uses. `/model` shows the names.

## Use your own API key

```sh
blinkcode login anthropic
```

It asks for the key, tries it, and saves it in the keychain of your system. Nothing is saved when the provider refuses it.

| Provider | Command |
|---|---|
| Anthropic | `blinkcode login anthropic` |
| OpenAI | `blinkcode login openai` |
| Google Gemini | `blinkcode login google` |
| DeepSeek | `blinkcode login deepseek` |
| Moonshot (Kimi) | `blinkcode login moonshot` |
| Z.ai (GLM) | `blinkcode login zai` |
| OpenRouter | `blinkcode login openrouter` |

A key in the usual variable, such as `ANTHROPIC_API_KEY`, works without this step.

You need an API key. A Claude or ChatGPT subscription doesn't work here.

## Run a model on your computer

Start [Ollama](https://ollama.com) or [LM Studio](https://lmstudio.ai), and then Blink Code. `/model` shows the models that are there.

```sh
blinkcode --model ollama:<model>
```

llama.cpp and vLLM work the same way, as `llamacpp` and `vllm`. Choose a model that can use tools, and give it a large context window. An agent reads much more than a chat does.

## Use your company's server

Any address works that speaks the OpenAI or the Anthropic API. Name it in `~/.config/blinkcode/settings.json`:

```json
{
  "providers": {
    "work": {
      "baseUrl": "https://llm.example.com/v1",
      "protocol": "chat",
      "apiKeyEnv": "WORK_KEY"
    }
  }
}
```

`apiKeyEnv` is the name of the variable with the key. Never write the key itself into this file. Then:

```sh
blinkcode --model work:<model>
```

## Use a Blink account

`blinkcode login` opens your browser. Then you have every model with one account and one balance. You need a paid [Blink plan](https://blink.new/pricing).

## See what it costs

`/usage` shows what the session has cost. To stop a run before it costs more than you want, when the price of the model is known:

```sh
blinkcode --max-budget-usd 2 -p "fix the failing test"
```

[All settings for models](https://github.com/blink-new/blinkcode/blob/main/docs/models.md)
