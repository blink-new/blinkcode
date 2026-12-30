# Benchmarks of Blink Code and other coding agents

Results and method: [docs/benchmarks.md](../docs/benchmarks.md).

| Part | What it does |
|---|---|
| `blinkcode_bench.model_server` | A model server that costs nothing: plays a script in Chat Completions, Responses and Messages, and writes down every request |
| `blinkcode_bench.speed` | Start, memory, CPU, download and prompt size of real releases, each run in a new container |
| `blinkcode_bench.report` | Writes `docs/benchmarks.md` from the files in `results/` |
| `harnesses/` | The pinned releases, one container image for all of them, and their settings |

```sh
uv run pytest               # needs Docker; costs nothing
uv run ruff check . && uv run ruff format --check .
```

**Rules**
- An agent, or a command a model chose, runs only in a container that holds no login, and never sees the environment of the person who started it.
- A number comes from a run or stays empty. Whatever could not be measured is named, with the reason.
- Nothing here calls a paid model unless a person starts it with a limit in dollars.
