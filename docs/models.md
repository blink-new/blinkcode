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
      // Only where the provider calls it something else.
      "nameAtProvider": "glm-5.4-fp8",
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

They hold for this model and no other. An effort chosen with `--effort` or `/effort` counts more. A price set here takes the place of the list's, and of what the provider says a call cost. A model whose price nobody knows is shown with "no price", never with $0. A server on your own computer that wants no key has none: its models are listed as "local" and add nothing to a total.

## Connect a provider

```sh
blinkcode connect                          # what is on this computer already
blinkcode connect openrouter               # a provider we know
blinkcode connect https://llm.example.com  # any address
blinkcode connect curl https://…           # a curl example, with these two words before it
pbpaste | blinkcode connect -              # an example, or lines from the settings of another tool
```

One of these is enough. The address is asked which models it has and which of the three forms it speaks, which costs nothing. A missing `/v1` is added, a wrong word about the form corrected, and both are said. A key is asked for only when the address wants one.

`blinkcode connect` alone looks for keys in variables, for Ollama, LM Studio, llama.cpp and vLLM, and in your own settings of OpenCode, Codex and Claude Code. It shows names and places, never a key, and changes nothing.

- **A key stays where it is** when it is in a variable. Any other goes to the system keychain, or with `--in-file` to a private file, never into the settings.
- **A saved key belongs to its address.** When the settings name another address, it isn't sent there until you save it again.
- **Nothing in an example is run**, also no command that prints a key.
- `--key-env NAME`, `--with-key`, `--protocol`, `--model`, `--name` and `--json` are for scripts. `--dry-run` shows what would be saved and asks nobody.
- `--list`, `--test NAME` and `--remove NAME` do what they say.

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

The first of these decides:

1. what you choose in the session with `/effort`
2. `--effort`, or the company's `effort` in its place
3. the `effort` of the model
4. `effort` for all models: `--settings`, `BLINKCODE_EFFORT`, then the settings files in the order above

`maxEffort` is a limit for all of them: with `medium` there, `--effort high` sends medium.

## Where prices come from

At Blink from the gateway's own list, which is read again when it is older than ten minutes. The program brings no price of its own along. Other providers' prices come from their lists, where they have them (OpenRouter, LiteLLM), or from your settings.

## What a provider does differently

Servers that speak the same protocol differ in small things. The built-in providers have theirs in `crates/models/src/endpoints.json`. The names in the last column are those of OpenCode's `compatibility`, and mean the same here.

| Name | What it says | Usual | OpenCode |
|---|---|---|---|
| `maxTokensField` | the field for the longest answer | `max_tokens` | `maxTokensField` |
| `reasoning` | how thinking is asked for: `none`, `object`, `effort` or `thinking` | `none` | |
| `reasoningField` | where an earlier answer has its thinking | `reasoning_content` | `reasoningField` |
| `reasoningRequired` | each earlier answer needs that field, also an empty one | by model | `requireReasoning` |
| `signatureRequired` | thinking without a signature is refused | `false` | `requireSignature` |
| `endsWithoutReason` | the server never says why an answer ended | `false` | `requireFinishReason`, turned around |
| `assistantAfterResults` | the person can't speak right behind a result | `false` | `requireAssistantAfterTool` |
| `conversationField` | the field that names the conversation | none | `supportsPromptCacheKey` for `prompt_cache_key` |
| `askForUsage` | tokens are only counted when asked for | `true` | `streamUsage` |
| `chatCacheMarks` | marks for the cache in Chat Completions: `none`, `everywhere` or `messages` | `none` | `cacheFormat` |
| `cacheMarks` | the same in Messages | `true` | |
| `parallelToolCalls` | several calls at once have to be asked for | `false` | |
| `outputSchema` | an answer can be held to a schema | `true` | |
| `refuses` | fields that are never sent | none | |
| `body` | fields for each request | none | `body` |

With `endsWithoutReason` an answer that was cut off can't be told from a whole one.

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
