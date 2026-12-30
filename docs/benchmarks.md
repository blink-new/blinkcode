# Blink Code benchmarks

**Measured results: not measured yet.** No paid model run has been made from this repository. The result tables below remain empty until a registered run produces result files and public trajectories.

## What will be measured

`bench/` compares `blinkcode` with Claude Code 2.1.358, OpenCode 2.7.0, Codex CLI 0.180.0, Pi 1.12.0, DeepSeek Harness at a recorded commit, and Kimi Code 2.12.0. Every arm uses one pinned provider endpoint, model, precision, effort, machine size, timeout, and network policy. A metering proxy outside each harness records request tokens, cached tokens, output tokens, and dollars in the same format.

The development set contains the task IDs selected by the fixed seed in `bench/data/split.json`. The checked-in IDs are a tiny control-plane fixture and do not represent a measured result. The held-out set is locked by the same registration artifact. The runner rejects held-out work without `--allow-held-out` and writes each explicit access to `set-access.jsonl`. Prompts, answers, and private task files are never copied into this repository.

## Repeat it

```sh
python3 -m bench.cli split --catalog bench/data/task_ids.json --seed 20261230 --out bench/data/split.json
python3 -m bench.cli budget --config bench/data/run.example.json
python3 -m bench.cli run --config bench/data/run.example.json --scripted
python3 -m bench.cli analyze --results bench/results --set development
python3 -m bench.cli speed --config bench/data/speed.example.json --scripted --out bench/results/speed.json
```

A paid run needs a dedicated evaluation key and the proxy endpoint. It must set `metering_proxy: true`, a positive dollar limit, an hours limit, and a private `task_root`. The runner reserves every trial in an append-only ledger before starting it. A crash leaves a running reservation that is never silently retried, so a recovery cannot charge a trial twice. The budget check stops before starting a planned run above either limit.

The Harbor adapter is `bench.blinkcode_harbor.agent:BlinkCode`. It accepts a static musl path or a pinned release URL plus SHA-256, configures the model endpoint, runs the fixed headless command, and writes an ATIF trajectory with usage and cost.

## Analysis rules

The primary measure is the mean solve rate across the two held-out benchmarks and the three core open models. Result-file `score` values are solve rates from 0 to 1. Each benchmark contributes one mean, so a larger task set cannot dominate the comparison. The primary comparisons are Blink Code minus Claude Code and Blink Code minus OpenCode. Repeats are averaged inside each task. The analysis uses paired task differences, a stratified sign-flip permutation test, 10,000-draw task bootstrap intervals, and Holm correction for those two comparisons. Cost and time are shown beside score. Provider errors and timeouts are reported in an infrastructure-failure column and never converted to zero scores.

Claims follow section 8.6 of `research/open-models.md`. A positive interval after Holm is required for a higher-score claim. An interval containing zero allows only a same-cost or no-difference statement under the specified width and cost conditions. A development or check-set gain is labelled tuned and cannot become a held-out claim.

## Speed

`bench.cli speed` makes a new isolated process and temporary home for every repeat in scripted mode. It records start to first frame, `--version`, resident memory after start and after 24 scripted tool calls, CPU while streaming, idle CPU, and binary size for every arm. It prints medians and min-to-max spread. Live mode requires a fresh-container command and never accepts a real login. The scripted model emits deterministic frames and never makes a network request.

## Integrity

No task name or answer is placed in a prompt template or executable. The runner reads the task instruction from the private task root. The proxy is the only configured provider URL. No arm is allowed to fetch a benchmark answer, change the timeout, or omit its trajectory. Every successful run includes the exact configuration hash, pinned version, fairness fields, raw usage, and ATIF trajectory path.
