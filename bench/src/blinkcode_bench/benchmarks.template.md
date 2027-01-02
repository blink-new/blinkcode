# Benchmarks

{measured}Made by `bench/` from its result files; don't edit it by hand. What isn't measured says so.

## Tasks solved with the same open model

{solved}
### How it is measured

- **Every harness gets the same** model, provider, effort, time, machine and network. A proxy outside the containers sets the first three, counts tokens and dollars the same way for all, and takes out tools that would search the web from the provider's side.
- **Every harness knows the model's true size:** context, longest answer, and that it sees images, with the settings the model's vendor publishes for that harness. By default Codex would work with a quarter of the context, and Claude Code and OpenCode would cut answers at 32,000 tokens. All of it is in [`arms.toml`](../bench/arms.toml).
- **[Harbor](https://github.com/harbor-framework/harbor) runs everything:** the task's own container, Harbor's own adapter for each rival, the task's own grader. Nothing of a task is changed.
- **The tasks** were written down with a hash before any tuning: [`tasks.json`](../bench/sets/tasks.json). The held-out ones are the other DeepSWE tasks and all of Terminal-Bench 4.1. Nobody looks at them, or at public runs of them.
- **Every trial counts.** A harness that crashes or runs out of time gets 0. A failure of the provider or the machine is tried again, at most twice, by one rule for all that doesn't look at the result, and has a column of its own.
- **The solve rate** is the mean over the tries of a task, the tasks of a benchmark, and the two benchmarks. The comparisons with Claude Code and OpenCode were named before the run; the others are secondary.
- **The test** pairs the harnesses by task and flips the sign of whole tasks, 10,000 times. The interval draws whole tasks, also 10,000 times. Holm's method corrects the two named comparisons.
- **The words follow the numbers.** Within 5 points on both sides counts as about the same. A wider interval around 0 allows no ranking.
- **A looked-up answer counts as failed.** Terminal-Bench tasks allow the internet, and their solutions are public. Every solved trial is searched for signs of that, a person reads those that show one, and until then the run has no result.

**What isn't known:** whether a model has seen a public task while it was trained.

### Repeat it

On Linux with Docker and [uv](https://docs.astral.sh/uv/). The first command only prints what the run would cost and how long it would take. The second one pays, stops at the limits you give it, and goes on where it stopped when you start it again.

```sh
cd bench
export DEEPSEEK_API_KEY=...
run="uv run --group harbor python -m blinkcode_bench.compare --set development --model deepseek-v4.1-flash-1214 --effort high --repeats 3 --out runs/dev-1"
$run
$run --limit DOLLARS --hours HOURS --spend
uv run python -m blinkcode_bench.report --add runs/dev-1
```

Without a key and without cost, the same way with a scripted model: `uv run --group harbor python -m blinkcode_bench.prove --out /tmp/proof`.

## Speed

{speed}

Every run: {source}.

### What is measured, and how

- **The programs** are the real releases, pinned with their hashes in `bench/harnesses/*/package-lock.json`. Each runs as its native program where there is one. Blink Code is built from this repository, as its releases are. Settings stay at their defaults, apart from what skips a login, a first-run tour, the question about trust and the check for updates, and lets shell commands run without asking. Codex runs without its own sandbox, because the container is one. All of it is in [`programs.toml`](../bench/harnesses/programs.toml).
- **The model** is a scripted server on the same machine. It speaks Chat Completions, Responses and Messages, and gives every program the same work. The container reaches nothing else, so no run costs money or depends on the network.
- **Start until the prompt takes a key:** from the start of the program in a pseudo-terminal of 120 by 40 until a typed letter shows on the screen. A letter is typed every 10 ms. The terminal answers questions as xterm does. The program has run before on this machine, so its file is in the disk cache; its home folder is new.
- **From Enter to the first request:** a prompt can take keys before the program behind it is ready. So a question is typed as soon as it does, which takes about a second, and the time from Enter until the request reaches the model server shows what was still to do. Without a request within half a second Enter is pressed again, and the time runs on from the first one. Such a time can be up to half a second too long.
- **Memory** is that of every process the program started, 5 seconds after the prompt is ready, and again 2 seconds after the 24th scripted tool call was answered. Pages that processes share are counted once.
- **CPU** comes from the kernel's clock of each process, ended ones included. The stream sends 1,000 short pieces of Markdown a second, about a token each, for 13 seconds; ten seconds in the middle count. Idle is a window of {idle} seconds with an empty prompt.
- **Tokens before your first word** are those of the first request with the prompt in it: instructions, tool list and context, without the prompt. The small project has 24 text files, a README and one commit. They are counted with the tokenizer of the model asked for ({tokenizer}).
- **Download** is the size of the published package files, compressed.
- **A cell counts** only if the program did the work for it: every command ran and gave its output back, the last answer showed on the screen, and so did every heading of the stream. What was measured before a command failed still counts. The reason for an empty cell is printed above.

### Repeat it

On Linux with Docker and [uv](https://docs.astral.sh/uv/), about 20 minutes:

```sh
cd bench
uv run python -m blinkcode_bench.speed.run --out results/speed/$(date +%F).json
uv run python -m blinkcode_bench.report
```

The result file holds every single run.
