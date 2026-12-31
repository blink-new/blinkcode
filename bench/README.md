# Benchmarks of Blink Code and other coding agents

Results and method: [docs/benchmarks.md](../docs/benchmarks.md).

| Part | What it does |
|---|---|
| `blinkcode_bench.model_server` | A model server that costs nothing: plays a script in Chat Completions, Responses and Messages, and writes down every request |
| `blinkcode_bench.swarm_tasks` | Jobs that can be split, for measuring a swarm: thirty small ones and some large ones, in [`swarm`](swarm), ours and public. `prove` runs their solutions in real containers |
| `blinkcode_bench.swarm` | Whether a swarm is worth it: the same jobs by a swarm, by one agent with the workers' model, and by the lead's model alone. What has to hold was written down before any run |
| `blinkcode_bench.speed` | Start, memory, CPU, download and prompt size of real releases, each run in a new container |
| `blinkcode_bench.sets` | Which public tasks are for tuning, and which nobody opens before the final run: [`sets/tasks.json`](sets/tasks.json) |
| `blinkcode_bench.proxy` | The only way from a harness to a model: counts every call the same way in all three formats, sets model and effort, holds the only copy of the key, stops at a limit in dollars |
| [`prices.toml`](prices.toml) | Prices and providers; no price is anywhere else |
| `blinkcode_bench.trials` | Runs every arm on every task through `harbor run`, says what each trial is worth by one rule, and never runs a finished one twice |
| `blinkcode_bench.prove` | The same with the scripted model: real harnesses, containers and graders, no cost |
| `blinkcode_bench.compare` | The command for a real run. Says what it would cost, and only runs with `--spend`, `--limit` and `--hours` |
| `blinkcode_bench.variants` | Blink Code against itself with one thing changed: each change is an arm beside it in the same run (`compare --variants`), and the report says calls, seconds and dollars as a part of the program as it is |
| `blinkcode_bench.estimate` | Dollars and hours from the tokens real runs used: ours first, then public ones ([`token-use.json`](token-use.json)) |
| `blinkcode_bench.answers` | Finds solved trials in which a harness may have looked up the answer, for a person to read |
| `blinkcode_bench.rivals` | What two of Harbor's adapters can't be told by an option: the model's true size and abilities |
| `blinkcode_bench.kits` | Harnesses installed beforehand, for tasks whose containers have no internet |
| `blinkcode_bench.blinkcode_agent` | Blink Code as a Harbor agent: uploads the static program, runs it headless, writes the trajectory |
| `blinkcode_bench.analysis` | Who solves more, by how much, and which sentences that allows |
| `blinkcode_bench.recall` | What the program still knows of a long session after it made room: 20 sessions with 10 questions each, [`sets/recall`](sets/recall/README.md). Free with a scripted model; about $0.40 with DeepSeek V4.1 Flash |
| [`arms.toml`](arms.toml) | The harnesses that are compared, rivals run by Harbor's own adapters |
| `blinkcode_bench.report` | Writes `docs/benchmarks.md` from the files in `results/`; `--add` takes in a finished run |
| `harnesses/` | The pinned releases, one container image for all of them, and their settings |

```sh
uv run --group harbor pytest               # needs Docker; costs nothing
uv run --group harbor python -m blinkcode_bench.prove --arms pi --out /tmp/proof
uv run ruff check . && uv run ruff format --check .
```

**Rules**
- Nobody, person or agent, opens a held-out task, or anyone's public runs of it. The list was written down before any tuning, with a hash. `sets/held-out-uses.jsonl` records every time a run opened it.
- An agent, or a command a model chose, runs only in a container that holds no login, and never sees the environment of the person who started it.
- A number comes from a run or stays empty. Whatever could not be measured is named, with the reason.
- Nothing here calls a paid model unless a person starts it with a limit in dollars.
