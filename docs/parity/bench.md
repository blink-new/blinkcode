# Features of `bench`

How to read this list: [parity.md](../parity.md).

## Proof that it is better

| ID | What a person can do or notice | What a test must see | Tier | Sources |
|---|---|---|---|---|
| F-0665 | Open models solve more tasks here than in other programs with the same model | On the frozen list of tasks, in containers, with the task's own hidden tests: solve rate and dollars for each, with their error ranges, beside OpenCode, Claude Code and Codex | core | ours |
| F-0666 | Anybody can repeat our numbers | The list was fixed before the first run, failures and timeouts count, and each number names its commit, model, prices and logs | core | ours |
| F-0667 | Start, first key, memory and download size are measured against the real other programs | Each program is its real release, and the table shows its version and the machine | core | ours |
| F-0668 | The tokens each program sends before the first prompt are measured | One recording for each program, with an empty project and with a normal one | core | ours |
| F-0669 | A session that another agent left unfinished gets finished | At least 24 of 30 cut-off sessions pass their hidden tests after one key press | core | ours |
| F-0670 | Undo brings back everything it promised | 100% of the covered bytes after 60 destructive commands, on macOS, Linux and Windows | core | ours |
| F-0671 | A swarm is only recommended where it helps | On 30 tasks that can be split: at least the solve rate of one agent, 1.5 times as fast, at most 2.5 times the cost; the page shows it if it misses | common | ours |
| F-0672 | More than 90% of the input comes from the cache from the second call on, with real providers that have one | Measured on whole tasks for each model we recommend, from the provider's own numbers | core | ours |
| F-0673 | The fresh reviewer earns its price | Solve rate and dollars with and without it, for each model; where it doesn't help it is off | common | ours |
| F-0674 | The judge of `auto` mode is measured | On a list of harmless and harmful calls: how many harmful ones it let through and how many harmless ones it stopped | common | ours |
