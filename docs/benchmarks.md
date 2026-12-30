# Benchmarks

Made by `bench/` from its result files; don't edit it by hand. What isn't measured says so.

## Tasks solved with the same open model

**Not measured yet.** No paid run has been made.

## Speed

Measured on 2026-12-30 at commit `f45b99f`: 5 rounds, each run in a new container without a login. Each cell is the median, with the lowest and the highest run.

|  | Blink Code<br>0.1.0, main at 3fa0dd3 | Claude Code<br>2.1.358 | Codex CLI<br>0.180.0 | OpenCode<br>2.7.0 | Pi<br>1.12.0 |
| --- | ---: | ---: | ---: | ---: | ---: |
| Start until the prompt takes a key, ms | — | **179** (174 to 207) | **45** (35 to 46) | **892** (862 to 909) | **459** (436 to 511) |
| `--version`, ms | 1 | **10** (9 to 11) | **8** (8 to 10) | **112** (107 to 122) | **381** (352 to 387) |
| Memory after start, MB | — | **139** (139 to 140) | **290** (289 to 290) | **386** (381 to 393) | **111** (111 to 112) |
| Memory after 24 tool calls, MB | — | **161** (160 to 165) | **325** (324 to 325) | **475** (473 to 478) | **116** (115 to 117) |
| CPU while 1,000 tokens a second stream in, % of a core | — | **7** (6 to 7) | **50** (50 to 53) | **38** (36 to 41) | **25** (24 to 27) |
| From a word sent to the word on the screen, in that stream, ms | — | **59** (56 to 61) | **46** (44 to 48) | **72** (69 to 75) | **8** (7 to 10) |
| CPU while idle, % of a core | — | **0.5** (0.5 to 0.6) | **0.3** (0.2 to 0.3) | **2.9** (2.9 to 3.1) | **0.9** (0.8 to 0.9) |
| Written to the terminal while idle, bytes a minute | — | **252** (252 to 380) | 0 | 0 | 0 |
| From a tool call to the next request, `cat` included, ms | — | **43** (41 to 50) | 31 | **50** (48 to 52) | **12** (11 to 13) |
| Tokens sent before your first word | — | 12,783 | 8,656 | 4,586 | 1,176 |
| Download for 64-bit Linux, MB | — | 166 | 163 | 131 | 27 |

**Blink Code:** The program answers `--version` and does little else so far. Its time says nothing about the finished one.

**Blink Code, 10 of 15 runs without a number:** the program ended during start. It said: "The screen is not part of this version yet. Run `blinkcode --help` to see what is."

**Pi:** Needs Node.js 22.19 or newer, which is not part of the download size.

**Machine:** 4 cores of Intel(R) Xeon(R) Processor @ 2.60GHz, 23 GB memory, Linux 6.1.158+ in a virtual machine (kvm), Docker 29.10.2. Compare the columns with each other; another machine gives other numbers.

Every run: [`bench/results/speed/2026-12-30.json`](../bench/results/speed/2026-12-30.json).

### What is measured, and how

- **The programs** are the real releases, pinned with their hashes in `bench/harnesses/*/package-lock.json`. Each runs as its native program where there is one. Blink Code has no release yet and is built from this repository. Settings stay at their defaults, apart from what skips a login, a first-run tour, the question about trust and the check for updates, and lets shell commands run without asking. Codex runs without its own sandbox, because the container is one. All of it is in [`programs.toml`](../bench/harnesses/programs.toml).
- **The model** is a scripted server on the same machine. It speaks Chat Completions, Responses and Messages, and gives every program the same work. The container reaches nothing else, so no run costs money or depends on the network.
- **Start until the prompt takes a key:** from the start of the program in a pseudo-terminal of 120 by 40 until a typed letter shows on the screen. A letter is typed every 10 ms. The terminal answers questions as xterm does. The program has run before on this machine, so its file is in the disk cache; its home folder is new.
- **Memory** is that of every process the program started, 5 seconds after the prompt is ready, and again 2 seconds after the 24th scripted tool call was answered. Pages that processes share are counted once.
- **CPU** comes from the kernel's clock of each process, ended ones included. The stream sends 1,000 short pieces of Markdown a second, about a token each, for 13 seconds; ten seconds in the middle count. Idle is a window of 15 seconds with an empty prompt.
- **Tokens before your first word** are those of the first request with the prompt in it: instructions, tool list and context, without the prompt. They are counted with the tokenizer of the model asked for (`deepseek-ai/DeepSeek-V4.1-Flash-1214@1589eba`).
- **Download** is the size of the published package files, compressed.
- **A run counts** only if the program did the work: every command ran and gave its output back, the last answer showed on the screen, and so did every heading of the stream. Otherwise the reason is printed above.

### Repeat it

On Linux with Docker and [uv](https://docs.astral.sh/uv/), about 20 minutes:

```sh
cd bench
uv run python -m blinkcode_bench.speed.run --out results/speed/$(date +%F).json
uv run python -m blinkcode_bench.report
```

The result file holds every single run.
