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

What you choose with `/model` or `/effort` is written to your own `settings.json`, so it counts for new sessions, too. Sessions that are open keep theirs. When something stronger decides for new ones, the answer names it. The last row of `/effort`, `default`, takes the level out again.

When the provider of the model you chose is no longer connected, or Blink no longer has it, a new session at the screen uses our choice and says so before you type anything. With `-p`, with a prompt that goes out at once, and for other programs the start fails instead, so that nothing goes where you didn't send it.

## A strong model for the plan, a cheaper one for the work

`"planModel": "zai/glm-5.4"` thinks while the session is in plan mode. After your yes to the plan the next request goes to `model`, which reads the conversation anew; a line says what that costs. `/model` during a plan is your word: it holds for this plan and all others of the session. Agents go by `model`, also while a plan is made. With `-p` nobody says yes, so a run in plan mode stays on `planModel`.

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

They hold for this model and no other. An effort chosen with `--effort` or `/effort` counts more. A price set here takes the place of the list's, and of what the provider says a call cost. Where the company limits what is spent in a day or a month, only a price it wrote itself counts. A model whose price nobody knows is shown with "no price", never with $0. A server on your own computer that wants no key has none: its models are listed as "local" and add nothing to a total.

## Models of other providers

`blinkcode connect` adds a server of your own, such as vLLM, LiteLLM, SGLang or llama.cpp: it asks where the server is, for its key if it needs one, which of its models you want and what to call it. `/connect` does the same in a session and goes on with the new model at once. With a server connected already, both show your servers first: use one, or change its models, its key or its address, or remove it. A key is saved in your keychain and goes only to the address it was given for. When you move a server to another host, its old key is forgotten and a new one is asked for. A key in the address, as in `?api_key=…`, is taken out and asked for, because the settings are plain text. A server that takes its key only there gets it from a variable: `"query": { "api_key": "${LLM_KEY}" }`. CLIProxyAPI and LiteLLM are found by themselves when they run on this computer at their usual ports: their address stands in the line already, and only the key is missing.

Or paste a `curl` example from the documentation of your server into the first page: its address, key, headers and model answer most of the questions. In a shell, write `blinkcode connect` in front of it. Nothing in an example is run, its key is shown nowhere, and what may hold another secret is left out with a word.

A script says all of it in one line, and nothing is asked:

```bash
printenv LLM_KEY | blinkcode connect https://llm.example.com/v1 --name llm --model qwen3 --context 32k --with-key
blinkcode connect - --name llm < example.txt
blinkcode connect --remove llm
```

Both write your own settings, which you can also edit by hand. Any address that speaks Chat Completions, Responses or Anthropic's Messages works there. A project's file can't add one.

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

`--model work:quick` uses it. Whoever names models means these: no others of that server are offered. The server is still asked for its list, because it says how large they are and what they cost. `"listModels": true` offers all of its models beside yours, and `false` asks nothing. Without `models` all are offered, except those whose names say that they make pictures, sounds or videos. To a provider that Blink Code knows by itself, such as `openai`, a name under `models` only adds something.

Where a server doesn't say how much a model can read, and Blink has a model of the same name, its size is taken as a guess and shown as `about 1M`. What the server says in an error counts more.

`protocol` is `chat`, `responses` or `messages`; without it requests go as `chat`. A proxy such as LiteLLM, New API or CLIProxyAPI has models of several makers behind one address, and each can have a `protocol` of its own under `models`, which counts before that of the provider: `"claude-opus-5-6": { "protocol": "messages" }`. Claude and GPT work best in the form of their maker, with their thinking and their cache, so `blinkcode connect` writes it for them as `tryProtocol` where the server speaks it. That one is only tried: when the server refuses the first request in it, the same request goes out in the form of the provider, a line says so, and it stays like that for the session. A `protocol` of your own is never changed. Where there is no more to say, `models` is a list of names, `["quick", "big"]`, and without `models` the address is asked which it has. Never write a key into this file: name its variable, or a command that prints it with `apiKeyHelper`, such as `op read op://work/llm/key`. The command runs again when the key is older than `apiKeyHelperTtlMs` (five minutes when nothing is said; the one of the provider counts before the one at the top) and when the provider refuses the key. It is asked with every start and for the list of `/model`. `docs/settings.schema.json` has every field.

`apiKeyHelper` at the top of the settings prints the key for Blink. `BLINK_API_KEY` counts before it, and a saved sign-in after it. When the command gives no key, nothing is sent: the saved sign-in may belong to another workspace. `/logout` ends it until you start Blink Code again, and `/login` passes it over for as long as the program runs, unless your company has set it.

## How hard a model thinks

The levels are off, minimal, low, medium, high, xhigh and max, and no model knows all of them. A missing one becomes the next lower one, so nobody pays for more than they asked for. The exception is a level whose meaning the maker documents: for DeepSeek, medium and xhigh are high. The screen shows the level that is really used, and a line says when it isn't the one you chose.

The first of these decides:

1. what you choose in the session with `/effort`
2. `--effort`, or the company's `effort` in its place
3. the `effort` of the model
4. `effort` for all models: `--settings`, `BLINKCODE_EFFORT`, then the settings files in the order above
5. what was measured to be enough for this model: `low` for DeepSeek V4.1 Flash. On a public board it solved as much as `high` (62.1% and 63.3%, within chance) for 26% less money and 22% less time, and so it did in the trials since the version of 14 December (66.7% and 65.3%); [the source](../crates/models/src/profiles/deepseek.json) has the details. No other model has a default of ours, so its provider decides.

`maxEffort` is a limit for all of them: with `medium` there, `--effort high` sends medium.

## Only providers that keep nothing

`"zeroRetention": true` sends requests to models only where nothing of them is kept, as far as that can be asked for. Everything else is refused before anything is sent, and `/model` leaves it out.

- **Blink and OpenRouter:** each request asks the providers behind the gateway to keep nothing (`provider.zdr`); the gateway itself isn't covered. A model without such a provider is refused.
- **A model on this computer** needs nothing. Ollama's `cloud` models run elsewhere and don't count as such. Whether another server on this computer hands requests on, the program can't see.
- **Every other provider** can't be asked. It is refused, unless your contract with it promises that and you say so: `"keepsNothing": true` at this provider in your settings.

**A company's rule is stricter.** With `policy.zeroDataRetentionOnly` in `managed.json` only two things count: a model on this computer, and a provider for which the company's own file sets `keepsNothing`. That goes for Blink and OpenRouter too, because asking the providers behind a gateway says nothing of the gateway itself. A company that has settled this writes the line, `{"providers": {"blink": {"keepsNothing": true}}}`, and each request still asks. Nobody can switch the rule off, and Blink at another address (`BLINK_APIS_URL`) isn't covered by that line.

This is about models. What a tool sends, such as a web search or an MCP server, goes where that tool sends it. Under a company's rule there is no web search, because the services behind it may keep what is searched for.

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
| `chatCacheMarks` | marks for the cache in Chat Completions: `none`, `everywhere`, `messages`, or `by_model` for the models that need them | `none` | `cacheFormat` |
| `cacheMarks` | the same in Messages | `true` | |
| `parallelToolCalls` | several calls at once have to be asked for | `false` | |
| `gzipUpTo` | requests go packed with gzip, up to this many bytes when unpacked. Set it only for a server that says it takes them | 8000000 at Blink, else never | |
| `lateTools` | tools of servers that are loaded in the middle of a conversation go in the way of the model's maker, where Claude, GPT-6 or Kimi K3 answers. `true`, `false`, or the forms of requests it is true for, such as `["messages"]`. Off for Claude and GPT-6, also at Anthropic's and OpenAI's own addresses, because it costs the cache. Measured at Blink on January 1, 2027, with two conversations each and 15 seconds between the calls: the call after a new tool read 0 and 0 of about 8,870 tokens from the cache with Claude Haiku 5.5 over Messages, and 0 and 0 of about 3,330 with GPT-6 Luna over Responses. With the description as text it was 7,888 and 7,883 of about 8,710, and 3,250 and 3,249 of about 3,320. Nobody has measured it at the two makers' own addresses. So measure before you switch it on. On at Moonshot for Kimi K3, not measured either. Where it is off, the model reads the description as text. Blink Code itself doesn't hand over such tools yet, so today this changes nothing | `false` | |
| `outputSchema` | an answer can be held to a schema | `true` | |
| `refuses` | fields that are never sent | none | |
| `body` | fields for each request | none | `body` |

With `endsWithoutReason` an answer that was cut off can't be told from a whole one.

## When room is made

A conversation is summarised when it fills 90% of the window. Models whose cached tokens are dear, or whose maker advises it, get an earlier limit from their profile: 400,000 tokens for Kimi, GLM, Claude and GPT, and 786,432 for DeepSeek. `compactAt` for a model and `compaction.atPercent` for all count more.

## What each family gets

Each family has a profile, a data file in `crates/models/src/profiles/` that names its sources. This is what a request through Blink has for one model of each:

<!-- made by the test `table` -->
| Family | Tried with | Protocol | Edits with | Your temperature | Effort | Longest answer | Makes room at | Words of its own |
|---|---|---|---|---|---|---|---|---|
| deepseek | `deepseek/deepseek-v4.1-flash-1214` | Chat Completions | `Edit` | fixed by its maker | none low high max | 131,072 | 786,432 | none |
| kimi | `moonshotai/kimi-k3.2-flash` | Chat Completions | `Edit` | fixed by its maker | low medium high xhigh max | 131,072 | 400,000 | none |
| glm | `zai/glm-5.4` | Chat Completions | `Edit` | used | low high max | 131,072 | 400,000 | none |
| qwen | `alibaba/qwen4-max` | Chat Completions | `Edit` | used | none low high xhigh | 65,536 | 90% of its window | none |
| minimax | `minimax/minimax-m4` | Chat Completions | `Edit` | fixed by its maker | low medium high xhigh max | 131,072 | 90% of its window | none |
| claude | `anthropic/claude-opus-5.6` | Messages | `Edit` | fixed by its maker | low medium high xhigh max | 64,000 | 400,000 | none |
| gpt | `openai/gpt-6.2-sol` | Responses | `apply_patch` | fixed by its maker | low medium high xhigh max | 128,000 | 400,000 | none |
| gpt-oss | `openai/gpt-oss-120b` | Chat Completions | `Edit` | used | low medium high | 32,768 | 90% of its window | none |
| gemini | `google/gemini-4-neon` | Chat Completions | `Edit` | used | low medium high xhigh | 65,536 | 90% of its window | none |
| default | `mistral/devstral-2` | Chat Completions | `Edit` | used | none | up to the provider | 90% of its window | none |
<!-- end -->

"Words of its own" are added to the system prompt. No family has any so far: only what a measurement proves to help gets in.
