# Performance limits

Measured on the release build, in CI, against a scripted model on the same machine. A limit goes down when we get faster, and never up without a reason in the pull request.

| What | Limit |
|---|---|
| Start to first frame | 50 ms |
| `--version` | 10 ms |
| Start to first request | 30 ms, and on a computer that needs over 0.6 ms to start the smallest program as much more as it is slower ([load.rs](../crates/cli/tests/load.rs)) |
| Key press to screen | 16 ms, also while an answer streams and in a session of 10,000 messages |
| Memory, idle in a new session | 40 MB |
| Memory, session of 10,000 messages | 150 MB |
| CPU, idle | 0.1% of one core |
| Binary, compressed download | 20 MB |
| Time our own code adds to each model call | 5 ms; the engine's part, with 4 MB of history, in [speed.rs](../crates/engine/tests/speed.rs) |
| Open a session of 100,000 events and 1 GB of tool output | 200 ms ([load.rs](../crates/store/tests/load.rs)) |
| Read one screen of it, anywhere | 8 ms (same) |
| Read a piece of a single result of 1 GB | 8 ms (same) |
| Save one event | 200 µs (same) |
| First page of 50,000 saved sessions | 20 ms (same) |
| Search in them, by title and text | 100 ms (same) |
| See what the open sessions do: the first look, and one after ten of them wrote | 250 ms, 50 ms (same) |
| The list of 50,000 sessions inside the program, right after the start and with two processors | 300 ms ([load.rs](../crates/cli/tests/load.rs)) |
| Open a session of 100,000 events and 1 GB of output in the program, until its last answer is on the screen | 1.5 s, one page 100 ms, 200 MB of memory (same) |
| The same with 190 MB of long texts: what was pasted, answered and thought, and what other agents wrote | 1 s, 200 MB of memory (same) |
| Find the sessions other agents have of a project, among 5,000 | 500 ms (same) |
| Undo `rm -rf` of 50,000 files | 2 s where the disk can clone files, 6 s elsewhere (same) |
| The same with `blinkcode dare`, until every file is back | 6 s ([load.rs](../crates/cli/tests/load.rs)); 1.8 s on 4 cores |
| Look at 50,000 files before and after a command that changes nothing | 600 ms (same) |
| Save a project of 50,000 files for the first time, in the background | 20 s (same) |
| Load a normal project: settings, policy, instructions, skills, agents | 5 ms ([load.rs](../crates/config/tests/load.rs)) |
| Load the settings of a project with 2,000 skills | 5 ms (same) |
| Find 2,000 skills, after the first frame | 60 ms (same) |
| From the start to the first request with 1,000 skills | 80 ms ([load.rs](../crates/cli/tests/load.rs)) |
| See that no settings or instructions changed, before a model call | 500 µs (same) |
| Reading 1,000 events of an answer | 5 ms ([benchmark](../crates/models/benches/decode.rs)) |
| Start 50 MCP servers that never answer | 10 ms ([load.rs](../crates/mcp/tests/load.rs)) |
| Take in what changed on MCP servers with 2,000 tools | 5 ms (same) |
| Search a million files for a text | 1.8 times as long as it takes to read them all ([load.rs](../crates/tools/tests/load.rs)); 1.6 s on 4 cores |
| Find a file among a million by name | Twice as long as walking the folders (same); 0.3 s on 4 cores |
| Decide about a command, with 200 rules | 200 µs for 95 of 100 everyday commands, and on a slower computer as much more as it is slower ([load.rs](../crates/permissions/tests/load.rs)) |
| Look up the files that rules refuse, before each command, in a project with 100,000 files | 10 ms (same) |
| 1 GB of output from a command | Three times as long as copying it line by line, and 200 MB (same); 4.5 s and 9 MB on 4 cores |
| What the sandbox adds to a command | 15 ms on Linux, where GitHub's machines take 6 to 9 ms with an Intel processor and 11 to 14 ms with one of AMD, and in proportion more on one that needs over 1.7 ms for the command alone; on macOS 50 ms on GitHub's virtual machines, which take 24 to 34 ms, and in proportion more on one that needs over 5 ms for the command alone; a real Mac takes about 12 ms ([load.rs](../crates/sandbox/tests/load.rs)) |

These are targets until the benchmark that checks them lands. Each row then links its benchmark.

## The whole program, beside others

Measured from outside by [the speed benchmark](benchmarks.md#speed), with the same scripted model for everybody. The goal is to be ahead of the best of the others on every row, so a limit moves when they get faster.

| What | Goal | Best of the others, December 30, 2026 |
|---|---|---|
| Start until the prompt takes a key | 30 ms | 45 ms, Codex |
| Memory after start | 40 MB | 111 MB, Pi |
| Memory after 24 tool calls | 50 MB | 116 MB, Pi |
| CPU while 1,000 tokens a second stream in | 5% of one core | 7%, Claude Code |
| From a word sent to the word on the screen | 7 ms | 8 ms, Pi |
| From a tool call to the next request, `cat` included | 10 ms | 12 ms, Pi |
| Tokens sent before the first word of the person | 2,500, tools included | 1,176, Pi; 4,586, OpenCode |
| Download | 15 MB | 27 MB, Pi, without Node.js |

Tokens are the one row where the smallest number isn't the goal: fewer only counts when the model solves as many tasks with them.

## The screen

Checked by [`crates/tui/tests/load.rs`](../crates/tui/tests/load.rs), and with the whole program by [`crates/cli/tests/load.rs`](../crates/cli/tests/load.rs). The measured numbers are from a cloud machine with 4 cores on December 30, 2026.

| What | Limit | Measured |
|---|---|---|
| Start to first frame, terminal that says its colors | 50 ms | 6 ms |
| The same, terminal that answers nothing | 50 ms | 37 ms |
| Key to screen while 1,000 tokens a second arrive | 25 ms in the middle, 60 ms at most | 10 ms, 16 ms |
| Written to the terminal while 1,000 tokens a second arrive | 40 KB a second | 19 KB a second; 159 with every changed row written again |
| Key to screen in a session of 10,000 messages, and there while an answer streams | 21 ms in the middle, 60 ms at most | 5 ms, 15 ms; 16 ms at most |
| Key to screen after `@`, while a million files are still being looked through | the same | 10 ms, 15 ms at most |
| Key to screen while a line of 10 MB is changed and a file of 1 GB is read, and with both open | the same | 5 ms, 15 ms; 16 ms at most |
| Session of 100,000 events and 1 GB of output: first frame, one key, one page | 5 ms, 2 ms, 4 ms | 0.4 ms, 0.07 ms, 0.13 ms |
| The same: memory | 150 MB | 97 MB |
| Session of 20,000 blocks with 500 agents: opened, the starts of all agents, the names of 300 models | 1.5 s, 60 ms, 16 ms | 0.35 s, 5 ms, 0.3 ms |
| 50,000 calls: the page of one, the list of all, a key in it, a call more behind it | 16 ms | 1.7 ms, 0.6 ms, 1.3 ms, 2.2 ms |
| Answer of 2 MB: the last frame of the stream | 5 ms | 0.8 ms |
| One line of 10 MB | 10 ms | 0.3 ms |
| Allocations for a frame | 60 | 31 |
| Idle: CPU, bytes written, memory | 0.1%, 0, 40 MB | 0, 0, 3 MB |

Key to screen is measured through a test terminal that looks every 5 ms, so up to that much of it is the test.
