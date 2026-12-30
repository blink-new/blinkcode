# Edge cases of `cli`

How to read this list: [edge-cases.md](../edge-cases.md).

## Plan mode

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| AGENT-252 | Headless run in plan mode waits for a yes that can't come | `blink -p "plan x"` in plan mode with stdin at `/dev/null` | Prints the plan and ends with a stated exit code | crash or hang, common | [gemini-cli#28913](https://github.com/google-gemini/gemini-cli/issues/28913) |

## Questions to the person

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| AGENT-268 | A question in a run without a person | `blink -p` and the model calls the question tool | The tool isn't offered, or returns at once "nobody can answer"; the run ends in time | crash or hang, common | [opencode#11899](https://github.com/anomalyco/opencode/issues/11899) |

## CI and containers

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| AGENT-462 | No terminal at all | `blink -p "x" </dev/null \| cat`, `setsid blink -p`, `TERM` not set, `TERM=dumb` | Plain text without control codes; ends with a stated code; no crash and no silence | crash or hang, common | [codex#19945](https://github.com/openai/codex/issues/19945) |
| AGENT-463 | The input stays open and nothing comes | `blink -p "x"` started by a program that keeps stdin open without writing | The answer comes; it doesn't wait for the end of input when a prompt is given | crash or hang, common | [opencode#52938](https://github.com/anomalyco/opencode/issues/52938) |
| AGENT-464 | A permission question in CI | `blink -p "push it"` without a rule for `git push` | Refused at once and named in the output; the exit code isn't 0 if the task failed for it | crash or hang, common | [opencode#54477](https://github.com/anomalyco/opencode/issues/54477) |
| AGENT-465 | The run ends with "success" while its agents still work | `blink -p` starts 3 background agents and ends its turn | It waits for them up to a stated limit; if the limit ends them, exit code and JSON say which | wrong result, common | [claude-code#85066](https://github.com/anthropics/claude-code/issues/85066) |
| AGENT-466 | The CI system stops the run | SIGTERM after 5 minutes, SIGKILL 10 s later; 5 agents and 3 commands run | Within 10 s all children are ended, the session is saved, the last JSON line is whole, exit code 143 | loses data, sometimes | ours |
| AGENT-468 | Running as root, or as a user without a home or a name | `--user 12345` without a line in `/etc/passwd`, `HOME` not set or `/`, read-only disk | Works with a stated folder, or names what is missing; nothing is written to `/` | crash or hang, common | [claude-code#58150](https://github.com/anthropics/claude-code/issues/58150) |
| AGENT-471 | Secrets of the CI show in the output | `printenv` run by the agent; `BLINK_API_KEY` in the environment | The own key isn't passed to commands, and known secret values are masked in output and session file | security, common | ours |
| AGENT-472 | JSON output is mixed with other lines | `--output json` with a warning from settings, a hook that prints, an MCP server that writes to stdout | stdout has only JSON, one object a line; the rest is on stderr | wrong result, common | [gemini-cli#2946](https://github.com/google-gemini/gemini-cli/issues/2946) |
| AGENT-473 | The reader of the output goes away | `blink -p … \| head -1` | Ends quietly, children too; no error text about a broken pipe | crash or hang, sometimes | ours |

## Reasoning

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| MODEL-151 | Reasoning shows in headless output, titles or commits | Session title made by a small thinking model that answers "<think>The user" | The title has no tag and no reasoning; a fixed fallback is used if nothing is left | confusing, sometimes | [opencode#53493](https://github.com/anomalyco/opencode/issues/53493) |

## Headless output

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| MODEL-304 | The end is lost when the reader is slow | Reader stops for 60 s after line 100, output of 400 KB, then reads on | Every line arrives, with the result line last; the program exits after all is written | loses data, common | [claude-code#101641](https://github.com/anthropics/claude-code/issues/101641) |
| MODEL-305 | The reader goes away | \| head -1 ; reader closes the pipe in the middle of an answer | Ends quietly with a documented code, stops the paid call and the child processes; no panic text | money, common | ours |
| MODEL-306 | Something other than JSON is on stdout | Retry notice, warning about a setting, update notice, output of a child process, a panic | In JSON mode every stdout line parses as one JSON object; the rest goes to stderr | wrong result, common | [gemini-cli#23061](https://github.com/google-gemini/gemini-cli/issues/23061) |
| MODEL-307 | A failure ends with exit code 0 | 401, 402, 429 until the retries end, empty answer, limit of steps, limit of money, permission refused, cut stream | Each has a non-zero documented code and a last result event with a machine-readable reason | wrong result, common | [opencode#76164](https://github.com/anomalyco/opencode/issues/76164) |
| MODEL-308 | The last event is missing | SIGINT, SIGTERM, error in the middle, limit reached; run 200 times | Exactly one final result event in every case, with usage and cost so far | wrong result, common | [opencode#26855](https://github.com/anomalyco/opencode/issues/26855) |
| MODEL-309 | The program does not exit after the answer | A background job, an MCP server or an open keep-alive connection is still there | Exits within 2 s of the result or says what it waits for; children are ended | crash or hang, common | [claude-code#39700](https://github.com/anthropics/claude-code/issues/39700) |
| MODEL-310 | Stdin is open and silent | Started from cron, CI or a parent program with a pipe that never closes, and with a prompt given as an argument | Starts without waiting for stdin for ever; if it waits it says so on stderr after 3 s | crash or hang, common | [opencode#11891](https://github.com/anomalyco/opencode/issues/11891) |
| MODEL-311 | Given stdin is dropped | cat log.txt \| blink -p "why?" ; and together with resume; and 20 MB of it | Both parts reach the model, or a clear error; never dropped silently | wrong result, common | [codex#60999](https://github.com/openai/codex/issues/60999) |
| MODEL-312 | A question can't be answered | Permission or a question to the person is needed, no terminal | Refused by rule at once, told to the model and in the result; no endless wait | crash or hang, common | ours |
| MODEL-313 | A started call has no end event | Interrupt or time out a tool and a subagent call; collect ids | Each started id has exactly one finished event with its state | wrong result, sometimes | [codex#64610](https://github.com/openai/codex/issues/64610) |
| MODEL-314 | Lines are broken or characters are wrong | Model text with \n, U+2028, NUL and 5 MB; Windows code page 437 | One object per line in UTF-8, all special characters escaped, no BOM | wrong result, sometimes | ours |
| MODEL-315 | Output with a schema is not checked | --output-schema with an array at the top, a schema file with a BOM, an invalid schema; the model answers with ```json fences or prose, or breaks the schema 5 times | The result fits the schema or the run fails with its own code; bad schemas are refused before the first paid call; never a hang | wrong result, common | [claude-code#27926](https://github.com/anthropics/claude-code/issues/27926) |
| MODEL-316 | The program reads its own output | blink -p "hi" --json \| tee log.jsonl in a folder the agent reads; or a hook starts blink again | No endless loop: nesting is detected by an environment variable and limited | money, rare | [gemini-cli#18292](https://github.com/google-gemini/gemini-cli/issues/18292) |
| MODEL-317 | Events of agents are mixed | 20 subagents write events at once | Lines are whole and each has the agent's id; order within one agent is right | wrong result, sometimes | ours |

## Injection

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| SAFE-140 | Crash report secret | Set `API_KEY=secret`, crash a child, inspect crash report. | Crash reports omit environment values, argv secrets, and tool payloads. | security, common | [csrc.nist.gov](https://csrc.nist.gov/pubs/sp/800/122/final) |
| SAFE-143 | Log rotation leak | Write secret at the exact log rotation boundary. | Neither old nor new log contains plaintext secret after rotation. | security, sometimes | [csrc.nist.gov](https://csrc.nist.gov/pubs/sp/800/92/final) |

## Colours and themes

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| TUI-165 | Output that isn't a terminal has colour codes, or a forced colour is ignored | Run `-p` into a file, a pipe and `less`, with TERM=dumb, FORCE_COLOR=1 and CLICOLOR_FORCE=1 | No escape byte in the file unless forced; machine-readable output never has any | wrong result, common | [claude-code#8561](https://github.com/anthropics/claude-code/issues/8561) |

## Starting and asking the terminal

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| TUI-283 | There is no terminal | Start with `</dev/null`, `\| cat`, `> out.txt`, in cron, `docker run` without `-t`, `ssh host blink`, and with only standard error a terminal | Interactive use isn't possible: a one-line message with the right flag and a non-zero code, no panic and no waiting | crash or hang, common | [gemini-cli#13924](https://github.com/google-gemini/gemini-cli/issues/13924) |
| TUI-284 | Standard input is a pipe with data and the person still wants to type | `git diff \| blink` in a terminal | The text is attached to the first message and keys are read from /dev/tty, or it's refused with a clear message | crash or hang, common | [github.com](https://github.com/anthropics/claude-code/blob/main/CHANGELOG.md) |
