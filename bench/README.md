# Benchmarks of Blink Code and other coding agents

Results and method: [docs/benchmarks.md](../docs/benchmarks.md).

| Part | What it does |
|---|---|
| `blinkcode_bench.model_server` | A model server that costs nothing: plays a script in Chat Completions, Responses and Messages, and writes down every request |
| `blinkcode_bench.speed` | Start, memory, CPU, download and prompt size of real releases, each run in a new container |
| `blinkcode_bench.sets` | Which public tasks are for tuning, and which nobody opens before the final run: [`sets/tasks.json`](sets/tasks.json) |
| `blinkcode_bench.proxy` | The only way from a harness to a model: counts every call the same way in all three formats, sets model and effort, holds the only copy of the key, stops at a limit in dollars |
| [`prices.toml`](prices.toml) | Prices and providers; no price is anywhere else |
| `blinkcode_bench.trials` | Runs every arm on every task through `harbor run`, says what each trial is worth by one rule, and never runs a finished one twice |
| `blinkcode_bench.prove` | The same with the scripted model: real harnesses, containers and graders, no cost |
| `blinkcode_bench.compare` | The command for a real run. Says what it would cost, and only runs with `--spend`, `--limit` and `--hours` |
| `blinkcode_bench.estimate` | Dollars and hours from the tokens real runs used: ours first, then public ones ([`token-use.json`](token-use.json)) |
| `blinkcode_bench.answers` | Finds solved trials in which a harness may have looked up the answer, for a person to read |
| `blinkcode_bench.rivals` | What two of Harbor's adapters can't be told by an option: the model's true size and abilities |
| `blinkcode_bench.kits` | Harnesses installed beforehand, for tasks whose containers have no internet |
| `blinkcode_bench.blinkcode_agent` | Blink Code as a Harbor agent: uploads the static program, runs it headless, writes the trajectory |
| `blinkcode_bench.analysis` | Who solves more, by how much, and which sentences that allows |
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

## Compare one Blink Code switch

Run the baseline and exactly one variant in separate result folders. The task
set, model, effort, repeats, machine, and provider stay identical. Every run
writes its ablation into `run.json`.

```sh
base='uv run --group harbor python -m blinkcode_bench.compare --set development \
  --model deepseek-v4.1-flash-1214 --effort high --repeats 3 --arms blinkcode'
$base --review-when always --out results/runs/abl-baseline --limit DOLLARS --hours HOURS --spend
$base --ablation review-off --out results/runs/abl-review-off --limit DOLLARS --hours HOURS --spend
$base --ablation reminder-off --out results/runs/abl-reminder-off --limit DOLLARS --hours HOURS --spend
$base --ablation own-addresses --out results/runs/abl-own-addresses --limit DOLLARS --hours HOURS --spend
$base --ablation own-look --out results/runs/abl-own-look --limit DOLLARS --hours HOURS --spend
$base --ablation many-edits --out results/runs/abl-many-edits --limit DOLLARS --hours HOURS --spend
$base --ablation edit-list --out results/runs/abl-edit-list --limit DOLLARS --hours HOURS --spend
$base --ablation larger-reads --out results/runs/abl-larger-reads --limit DOLLARS --hours HOURS --spend
$base --measure own-look,own-addresses --review-when always \
  --out results/runs/abl-own-look-own-addresses --limit DOLLARS --hours HOURS --spend
$base --measure many-edits,edit-list,larger-reads --review-when always \
  --out results/runs/abl-fewer-calls --limit DOLLARS --hours HOURS --spend
uv run python -m blinkcode_bench.ablations \
  --baseline results/runs/abl-baseline --variant results/runs/abl-own-look
```

Use the same final held-out set only after the code is frozen and open it with
`--open-held-out`. The comparison output pairs each task and reports solved
rate, seconds, dollars, receipt review status, and `cache_read_input_tokens`.
A run without `--spend` only prints the estimate and never starts a harness.
`--review-when always` makes the fresh-review and own-look runs use the same
review policy. `--measure own-look,own-addresses` enables both engine
measurement switches, and the order is recorded in `run.json`.
The ablation report also shows model calls, edits per answer, `Read` calls and
`sed -n` calls.
