# Blink Code benchmark harness

This directory measures `blinkcode` and pinned rival harnesses on the same model,
provider, effort, machine, time limit, and network policy. It is deliberately
small and uses only Python's standard library. A scripted model is the default
transport for development and speed checks. No command in this directory can
reach a paid model unless an operator explicitly supplies a metering-proxy
endpoint and `--allow-network`.

## Repeat a run

```sh
# Create a fixed, public split from a downloaded task-id list.
python3 -m bench.cli split --catalog bench/data/task_ids.json --seed 20261230 \
  --out bench/data/split.json

# Inspect spend and wall-clock exposure. This never starts a harness.
python3 -m bench.cli budget --config bench/data/run.example.json

# Exercise the complete runner without a login or network.
python3 -m bench.cli run --config bench/data/run.example.json --scripted

# Analyse completed result files. Held-out data needs an explicit flag.
python3 -m bench.cli analyze --results bench/results --set development
python3 -m bench.cli analyze --results bench/results --set held_out --allow-held-out

# Measure process overhead with a scripted model in fresh containers.
python3 -m bench.cli speed --config bench/data/speed.example.json --scripted
```

The final run must use a dedicated metering proxy that forwards to one pinned
provider. The proxy records request and response token counts for every arm,
and the runner records the provider, model, effort, precision, machine, timeout,
network policy, binary version, and configuration hash beside every result.

`bench/data/split.json` is a registration artifact. Its task IDs are public, but
prompts, answers, and task files are never copied into this repository.
