# Benchmarks

Made by `bench/` from its result files; don't edit it by hand. What isn't measured says so.

## Tasks solved with the same open model

**Not measured yet.** No paid run has been made.

## Speed

{speed}

Every run: {source}.

### What is measured, and how

- **The programs** are the real releases, pinned with their hashes in `bench/harnesses/*/package-lock.json`. Each runs as its native program where there is one. Blink Code has no release yet and is built from this repository. Settings stay at their defaults, apart from what skips a login, a first-run tour, the question about trust and the check for updates, and lets shell commands run without asking. Codex runs without its own sandbox, because the container is one. All of it is in [`programs.toml`](../bench/harnesses/programs.toml).
- **The model** is a scripted server on the same machine. It speaks Chat Completions, Responses and Messages, and gives every program the same work. The container reaches nothing else, so no run costs money or depends on the network.
- **Start until the prompt takes a key:** from the start of the program in a pseudo-terminal of 120 by 40 until a typed letter shows on the screen. A letter is typed every 10 ms. The terminal answers questions as xterm does. The program has run before on this machine, so its file is in the disk cache; its home folder is new.
- **From Enter to the first request:** a prompt can take keys before the program behind it is ready. So a question is typed as soon as it does, which takes about a second, and the time from Enter until the request reaches the model server shows what was still to do. Without a request within half a second Enter is pressed again, and the time runs on from the first one.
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
