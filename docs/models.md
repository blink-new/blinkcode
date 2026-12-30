# Models

## Which model answers

The strongest of these names it:

1. what you choose in the session with `/model`
2. the company's `managed.json`
3. `--model`
4. a file or JSON given with `--settings`
5. `BLINKCODE_MODEL`
6. `.blinkcode/settings.local.json`, yours for this project
7. `.blinkcode/settings.json`, the project's
8. your own `settings.json`
9. our choice, `deepseek/deepseek-v4.1-flash-1214`

`deepseek`, `kimi` and `glm` are short for the newest model of each that was tested here. `provider:model` names a model at another provider than Blink.

## Settings for one model

```jsonc
{
  "models": {
    "zai/glm-5.4": {
      "effort": "high",
      "contextWindow": 200000,
      "compactAt": 150000,
      "maxOutputTokens": 32000,
      "temperature": 0.3,
      // Dollars for a million tokens.
      "price": { "input": 1.2, "cachedInput": 0.15, "output": 4 },
      // Added to each request as they are.
      "extraFields": { "top_k": 40 }
    }
  }
}
```

They hold for this model and no other. An effort chosen with `--effort` or `/effort` counts more. A price set here takes the place of the list's, and of what the provider says a call cost. A model whose price nobody knows is shown with "no price", never with $0.

## Models of other providers

Any address that speaks Chat Completions, Responses or Anthropic's Messages works from your own settings. A project's file can't add one.

```json
{
  "providers": {
    "work": {
      "name": "At work",
      "baseUrl": "https://llm.example.com/v1",
      "protocol": "chat",
      "apiKeyEnv": "WORK_KEY",
      "headers": { "X-Team": "${TEAM}" },
      "models": {
        "quick": { "id": "org/quick-v2", "contextWindow": 200000, "price": { "input": 0.5, "output": 2 } },
        "big": {}
      }
    }
  }
}
```

`--model work:quick` uses it. Where there is no more to say, `models` is a list of names, `["quick", "big"]`, and without `models` the address is asked which it has. Never write a key into this file: name its variable. `docs/settings.schema.json` has every field.

## How hard a model thinks

The levels are off, minimal, low, medium, high, xhigh and max, and no model knows all of them. A missing one becomes the next lower one, so nobody pays for more than they asked for. The exception is a level whose meaning the maker documents: for DeepSeek, medium and xhigh are high. The screen shows the level that is really used, and a line says when it isn't the one you chose.

## What each family gets

Each family has a profile, a data file in `crates/models/src/profiles/` that names its sources. This is what a request through Blink has for one model of each:

<!-- made by the test `table` -->
| Family | Tried with | Protocol | Edits with | Your temperature | Effort | Longest answer | Words of its own |
|---|---|---|---|---|---|---|---|
| deepseek | `deepseek/deepseek-v4.1-flash-1214` | Chat Completions | `Edit` | fixed by its maker | none low high max | 131,072 | none |
| kimi | `moonshotai/kimi-k3.2-flash` | Chat Completions | `Edit` | fixed by its maker | low medium high xhigh max | 131,072 | none |
| glm | `zai/glm-5.4` | Chat Completions | `Edit` | used | low high max | 131,072 | none |
| qwen | `alibaba/qwen4-max` | Chat Completions | `Edit` | used | none low high xhigh | 65,536 | none |
| minimax | `minimax/minimax-m4` | Chat Completions | `Edit` | fixed by its maker | low medium high xhigh max | 131,072 | none |
| claude | `anthropic/claude-opus-5.6` | Messages | `Edit` | fixed by its maker | low medium high xhigh max | 64,000 | none |
| gpt | `openai/gpt-6.2-sol` | Responses | `apply_patch` | fixed by its maker | low medium high xhigh max | 128,000 | none |
| gpt-oss | `openai/gpt-oss-120b` | Chat Completions | `Edit` | used | low medium high | 32,768 | none |
| gemini | `google/gemini-4-neon` | Chat Completions | `Edit` | used | low medium high xhigh | 65,536 | none |
| default | `mistral/devstral-2` | Chat Completions | `Edit` | used | none | up to the provider | none |
<!-- end -->

"Words of its own" are added to the system prompt. No family has any so far: only what a measurement proves to help gets in.
