# How Blink Code is built

What the program promises, how its parts fit, and the names everybody uses. Change this file in the same pull request as the code it describes.

## The promise

**Open models that finish the job, with the cost and every change in plain sight.**

It is for a developer who runs coding agents for hours a day and wants open models to do most of the work. Three things must be better than anywhere else:

1. **You see the meter.** Tokens, dollars and cache hits of every call, subagents included, always on screen. A budget stops the work before it is crossed.
2. **Nothing happens that you didn't allow, and everything can be undone.** Commands run in a sandbox by default. Undo covers edits and what commands changed or deleted in the project. No update installs itself. No port is open. No telemetry.
3. **Open models do their best work here.** Each model gets its own protocol, tool set and settings, proved by a published benchmark.

## Names

| Thing | Name |
|---|---|
| Program | `blinkcode` |
| Your settings | `~/.config/blinkcode/settings.json` (`%APPDATA%\blinkcode` on Windows; `XDG_CONFIG_HOME` is honoured) |
| Project settings | `.blinkcode/settings.json`, shared; `.blinkcode/settings.local.json`, yours |
| Company policy | `/etc/blinkcode/managed.json`, `/Library/Application Support/Blinkcode/managed.json`, `C:\Program Files\Blinkcode\managed.json` |
| Data | `~/.local/share/blinkcode/`: `sessions/`, `changes/`, `logs/`, `memory/`, `plugins/` (`XDG_DATA_HOME` is honoured) |
| Copies of a project for a swarm | `~/.local/share/blinkcode-swarms/` |
| Environment | `BLINKCODE_*`; `BLINKCODE_HOME` moves settings and data together, for tests |
| Sign-in shared with the `blink` CLI | `~/.config/blink/config.toml` |

Settings are JSON with comments. A wrong key or value is reported with its line and left out; the rest still applies. Every value knows its file and line. [settings.schema.json](settings.schema.json) is made from the code and completes keys in an editor.

**Precedence, strongest first:** company policy, command line, `BLINKCODE_*` variables, project local, project (the nearest folder first), user, defaults. Lists of permission rules add up across levels, and a `deny` anywhere wins. Of a spending limit the smallest counts. A person's own "off" beats a project's "on".

**Settings of OpenCode and Codex** are not read in place. `blinkcode import` shows line by line what becomes what and what has no equal here, and writes after a yes. It copies no key, doubles nothing, keeps what the person has set here, and says aloud where something would be allowed that wasn't there. A project's file brings no provider, no MCP server and no program. What such a file would allow here, open or set as a variable is shown apart, above the question. With `--yes` it comes over only in a folder the person trusts, and one line says what was left out. What only tightens always comes over. The start names such files once, `doctor` every time.

**A mistake never switches off a protection.** This holds for `deny`, `ask`, the sandbox, spending limits and company policy:
- A misspelled key such as `dney` is read as the one that was meant, and the person is told.
- If a refusal can't be read at all, or the file is cut off, the program becomes careful until it is corrected: no allow rule counts, the sandbox stays on, and every call is asked about.
- A company policy with any mistake in it stops the start, and the message names the file.
- A file that breaks while a session runs keeps its last good content.

**No migration.** Where another tool's public format exists, we read it as it is: `AGENTS.md`, `CLAUDE.md`, `.claude/{settings.json,agents,skills,commands,rules}`, `.agents/skills`, `.mcp.json`. Our own file wins over a foreign one with the same name. The `/context` screen shows which file each instruction came from.

**Instruction files**, in the order the model gets them, where a later one counts more: the company's; yours (`~/.config/blinkcode/AGENTS.md`, `~/.claude/CLAUDE.md`, and `rules/`); then each folder from the root of the repository down to where you work: `AGENTS.md`, `CLAUDE.md`, the same in `.blinkcode` and `.claude`, their `rules/*.md`, and `AGENTS.local.md` and `CLAUDE.local.md`.
- Nothing above the repository is read. A deeper folder's files are read when work gets there, except in folders of dependencies such as `node_modules` and `vendor`.
- `@path` imports a file, five steps deep at most, each file once. A project can import a file outside itself only after you said yes to that file. Keys, logins and `.env` files are never read, and neither is an address.
- One file gives at most 64 KB and all together 160 KB, and never more than about a fifth of the model's window. What was cut is told to you and to the model.
- Characters nobody can see are written out, so you can read everything the model gets.
- A change during a session is added at the end of the conversation, so the cache stays.

**Notes** the agent keeps are Markdown files under `memory/`, never in the repository: one folder for you, one for each project. Worktrees share the notes of their main folder; clones have their own. `MEMORY.md` lists them, newest first, and the model gets the first 200 lines. Nothing that looks like a key is saved. The agent reads, saves and forgets notes by name with its tool `Notes`. When an MCP server has tools for notes, the model hears that the person's own are there. Reading one needs no question; saving does, because a note steers every later session and its words may come from a web page.

**Skills, commands, agents and output styles** are found in the folders `skills`, `commands`, `agents` and `output-styles` of the company, of `~/.config/blinkcode`, `~/.agents` and `~/.claude`, of `.blinkcode`, `.agents` and `.claude` in the project, and of plugins.
- One rule for two with the same name: company, then project (the nearest folder first), then yours; in one folder `.blinkcode` before `.agents` before `.claude`, and a skill before a command. The list shows which one counts and which it hides. What a plugin brings is called `plugin:name`, and a command of the program can't be replaced.
- A file with a mistake is listed with its line and not loaded. It never loads with other rights than were written.
- A project's skill or agent gets the rights, hooks and servers it gives itself only once you said yes to them, and so do the model and the effort a skill asks for, because they can cost more. What it takes away counts at once.
- **While a skill is in use, its head counts.** Its effort holds until the turn is over, and its model too when you started it: a model can't move its own turn to another one. Its hooks run from its first use on. Its rules for tools are a loan that ends with the turn, however that ends. They never beat a rule that says no, and an agent started meanwhile gets the refusals and not the rights. With `context: fork` all of this holds for the skill's own agent alone.
- `$1` is the first argument, or `$0` in a text that uses it; `$ARGUMENTS` is all of them as typed. In a shell line an argument is passed as a variable, so it is never run.
- **A list of tools is a limit, so it never fails in silence.** Names count in any case, and those that Claude Code has for the same tools count too. A key or a list that is almost right keeps the agent or skill out, and a name one letter away from a tool of ours is said. It never becomes a right.

**Plugins** use the public format of Claude Code: `.claude-plugin/plugin.json` and `marketplace.json`. They come from a folder, a Git repository or a marketplace of either. Installing copies files and runs nothing. The question before it shows every hook, server, language server and right, and says once what has no effect here. The commit and a hash of all files are kept, and changed files are not loaded. At project level both are written into the shared settings, so everybody gets the same files. An update gets a folder of its own, and a running session keeps the version it has.
- Where a project asks for one version, `plugin install` gets that one. The question names it and the newest, because an old version can have a known hole. The version that counts elsewhere stays.
- What a plugin's skills allow themselves counts only as far as it was shown before the yes. When nobody was asked, the person hears it once in a session, with the command that asks.
- Of a marketplace only its list is kept, and of a repository only the plugin's own folder, without history. What the list says about a plugin counts like the plugin's own manifest: which skills, commands, agents, hooks and servers belong to it.
- A link inside a plugin is followed when it stays inside the plugin or its marketplace. Any other is left out and named. A path that leads out of the plugin is refused.
- A plugin can bring a language server for files we have none for. It starts in the sandbox like every other one.

**The list of skills in a request** has at most 4,000 tokens, and at most two of a hundred that the model can read at once. Few skills are all described there. With more, every name is in it, with whole descriptions for those used last (`skills-used.json` in the data folder; a session with `--no-session-persistence` isn't counted). `Skill` with words instead of a name describes the five that fit best.

**On and off:** each skill, command, agent, output style, MCP server and plugin has a switch under `enabled` in the settings of the level you pick. `*` stands for all others.

## Parts

```
        tui ─┐                       ┌─ models   (ModelClient)
   headless ─┼─ Command ▶ engine ◀───┼─ tools    (Tool)
 app server ─┘  ◀ Event     │        ├─ sandbox  (CommandRunner)
                            │        ├─ store    (FileJournal, sessions)
                            │        └─ mcp      (Tool, for each server's tools)
                 config, permissions, account
```

| Crate | Owns | Knows about |
|---|---|---|
| `protocol` | Shared types | nothing |
| `api` | Traits | `protocol` |
| `net` | The one HTTP client: proxy, certificates, redirects, and what to say when the network fails | nothing |
| `models` | Chat Completions, Responses and Messages clients; decision models; model list; [a profile for each model](models.md) | `api`, `net` |
| `account` | Sign-in, keys, plan, balance, usage of the Blink account | `protocol` |
| `update` | New versions: telling about one, installing it when asked, going back | `net` |
| `config` | Settings, policy, trust, instruction files, memory, skills, agents, commands, plugins | `protocol` |
| `permissions` | Rules, reading shell lines, the table of commands, the decision | `protocol`, `config` |
| `judge` | In `auto`: the case, the questions to a decision model, the second look, and the cases it is measured with | `api`, `models`, `config` |
| `sandbox` | Running commands: process groups, output limits, confinement on each system | `api` |
| `store` | Session files and their index, the change journal, undo | `api` |
| `tools` | Built-in tools | `api`, `lsp`, `net` |
| `lsp` | New errors after an edit, from the language servers a person has | `api` |
| `mcp` | MCP client, its sign-in, and our own MCP server | `api` |
| `swarm` | What a swarm may do next, its copies of the project, joining and proving their work | `protocol`, `config` |
| `engine` | The loop, subagents, compaction, hooks, budgets, and the agents of a swarm | all of the above |
| `tui` | The screen | `protocol` |
| `cli` | The program: arguments, headless output, update, doctor | everything |

Everything that talks to the network does it through `net`, so a proxy or a company certificate is set once. A leaf crate never depends on the engine, and `tui` never on anything but `protocol`. CI checks both.

**One process.** No background server starts by itself. One engine runs many sessions and agents as tasks.

**Queues are bounded.** Text that arrives faster than it can be drawn is merged, never dropped. A slow reader gets a fresh snapshot instead of a growing queue.

## One turn

1. Collect the prompt, attachments, and notes about what changed since the last turn. Characters nobody can see are taken out of a prompt, and the person is told; what emoji, flags and scripts need stays.
2. Send the request. The system prompt stays byte for byte the same during a session, tools are only added at the end, and history is only added to. This is what makes caching work.
3. Stream the answer to the screen. An answer that ends without a finish reason is a failure to retry, never a finished turn.
4. For each tool call: repair and validate the arguments (`prepare`), run `PreToolUse` hooks, ask `access`, ask the permission engine, run it, run `PostToolUse` hooks. A hook comes first because it may change the arguments, and what is asked is what runs. After a yes the permission engine is asked once more: a question can stay open for an hour, and when a link leads elsewhere by then, or a rule or the mode has changed, it is a new question. Calls that only read run side by side, ten at a time; the others run one after another. The same writing call twice in one answer runs once. A call to a tool that is not in the list runs too, by its name or through `CallTool`.
5. Send results back, and any message the person typed meanwhile. Repeat until the model stops calling tools.
6. If files changed, and the settings (`review.when`: always, large, never) say so, a fresh reviewer checks the work against the task once. It gets the task and the difference, never how the work was done, and has tools to read and run what is there; it changes nothing. After 10 steps it has to answer, and hears before the last one that it is the last. What it finds goes back to the agent. The receipt keeps the finding also after a repair, because nobody looked again, and a reviewer that came to no end is no review: the receipt says "Nothing found in 10 steps". The answer stands on the screen before the review begins, and a new prompt ends it. With `large`, a change of 30 lines or fewer is not reviewed when a test or build passed after the last edit, unless it touches files that rules, builds or CI depend on, or takes a line out of a test.
7. End with a receipt: the commands that proved the work as it is now, what nothing proved, what the reviewer said, the files, the tokens and the dollars. A claim without a check is shown as unproved.

**The receipt** is made from exit codes and files, never from the model's words. A command counts as a check when it runs tests, a compiler or a linter, its exit code is known, and no file changed since. Models hide that code all the time (`npm test | tail -20`, `npm test > log; code=$?; …`), and a run of its own for it would cost the person twice. So for a line that hides a check bash notes `$?` and `PIPESTATUS` before each command: in a trap whose only word is one of `case`, which runs nothing, so the command sees, prints and ends exactly the same. The check then counts by itself, with its own exit code. This is done only for a line that is a plain row of commands, and what was noted has to fit it step by step. Otherwise (`if npm test; then …`, `set -x`, no bash) nobody knows: the receipt says so in plain words, and nobody asks again. When the last answer says that tests pass, the code builds or the linter is clean, and no check shows it, the model is told once. It adds only what the check showed, and with `-p` both parts are the answer; an answer in JSON is given again as a whole. What it still claims then, or doesn't speak of again, is listed as unproved. Claims are found in ten languages. A turn that changed files and checked nothing says so too: nothing was run, or a check ran before the last change and none after it. A run without a screen writes it to standard error, below the answer.

**Words in the middle of the work** stand at the end of a result, so that everything before them stays cached. The first change after a check comes back with a line that nothing has checked it yet; the model's profile or `remindToCheck` in its settings switches that off. When half and when 80% of the money or time of a run is used, the model hears how much, and at 80% that it should bring the work to a good end.

**The head of the window** counts what is the work of the session: the files that are different from the last commit, without those that lay there already when it began and are as they were. In a file that somebody had begun before, only what came on top counts. A session that goes on later knows what it changed before. Git may take its time for the first answer: until then the count of the turn stands, and what the session has done meanwhile is still counted as its own. A file that somebody had begun and the session changed before that answer counts as a whole. `/diff` shows all that isn't committed. Where a home folder is the repository, Git isn't asked before the first change, and then everything counts: nobody's documents are gone through by themselves.

**The list after `@`** begins with the three files that were changed last, and their folders; files that all came in one second are a checkout and nobody's work. Then all follow by name, those nearer to the top first. A name that begins with a dot is offered once a dot was typed, except `.github/` and examples such as `.env.example`. A file with keys or passwords by its name, such as `.env`, is offered only when its whole name was typed. What Git ignores isn't there unless `screen.respectGitignore` is off. A home folder is never gone through: its own files and folders are offered, and what is in a folder once it was typed with its `/`, such as `@projects/ex`. Nothing else in it is opened, so no system asks for the documents or downloads.

**Attachments.** `@path` in a prompt, `-f` and `-i` add a file as it is now, `@path#20-45` some lines, a folder its list of names, and `@agent` asks for that agent. What a rule forbids to read isn't attached. What can't be attached is said to the person, and the prompt goes on without it. An attached file counts as read.

**Plan mode** denies every change, also for agents. The agent shows its plan with `ExitPlanMode`. Yes carries it out in the mode the person picks, and the plan outlives a summary of the conversation. No goes back with the person's words. Without a person nobody can say yes, so a run with `-p` ends with the plan.

**Retries** belong to the engine: at least 10 and for at least two minutes, ten without a person, with growing waits and jitter, never shorter than `Retry-After` (a provider that says 0 is asked again at once three times, then the waits grow), shown on screen, and only when no tool of that answer has run. **An interrupted call** still gets a result in the history ("interrupted by the user; may have partly run"), because every model API needs one.

**Answers that aren't one.** An empty answer is asked for four times more, with growing waits, and twice when the model only thought. An answer cut by the output limit is continued up to five times, and a call it cut is never repaired or run. A call written as text is never run; the model is told, twice at most. Where no tool was offered it is no answer at all, also when a model is asked beside the conversation, for a summary for example. Announced work or an open to-do list is pushed once, and never after a question. Ten answers in a row without a readable call end the turn.

**Hooks** use the public format of Claude Code: the same events, JSON on standard input, exit codes and JSON answers. They run as commands or web requests, get the person's environment without our keys, and at most 10 minutes, or 30 seconds where the person waits. A hook that says no wins over every rule that says yes; its yes answers a question, and never beats a rule that says no. Hooks at `SessionStart`, `SessionEnd`, `UserPromptSubmit`, `PreToolUse`, `PostToolUse`, `PostToolUseFailure`, `PostToolBatch`, `PermissionRequest`, `PermissionDenied`, `Notification`, `Stop`, `StopFailure`, `SubagentStart`, `SubagentStop`, `PreCompact`, `PostCompact` and `Interrupt` run. A hook that is added or changed while a session runs counts from the next call on; one that came with the project waits for the person's yes first. The start of the session is over by then, so one for `SessionStart` runs with the next prompt, once. A prompt that a hook refuses is back in the prompt line, and the reason stands beside it until the next prompt is sent. `/hooks` lists them by whose they are and by moment, with what each one matches and runs, and says of one that its script isn't there or that it waits for a yes. Below them stands what hooks have told the model.

**Agents** have a conversation, model and tools of their own and share the session's money, rules and questions. Sixteen work at a time, 200 in a session, two levels deep; the settings change the first and the last. One with a limit of steps hears before the last that it has to answer now. Before more than eight work at the same time (`agents.askAbove`) the person is asked once, with the price, and a yes counts for as many from then on. After a no, or without a person when the setting is there, as many start as are allowed, and the model hears why the others didn't. None has more rights than the one that started it, and a no from the person holds for all. A model can't start one on a dearer model than its own. What comes back is the report, cut to 30,000 characters with the whole in a file, and facts from us: how it ended and how many tools it used. One in the background wakes whoever started it. A stopped or finished agent can be gone on with until the session ends. When a provider asks for quiet, all wait.

**When something of ours breaks** (a panic), the program ends, on whatever thread it was: nobody knows what is still right. The terminal is given back first. Then one line says that it was our mistake and where the report is, and the next one names the command that goes on with this session, if something was said in it and it is kept. The exit code is 101. The report in `logs/mistakes.log` has the place in our code, the version, the system and the size of the window, and nothing of the conversation: the texts and values that Rust puts into such a message are left out, keys are masked, and it has 200 characters at most. Nobody else on the computer can read it. When something breaks on the way, or the disk doesn't answer for five seconds, it ends all the same. What was done is saved, and agents that were at work can be gone on with. Agents that go on after one of them broke would cost everybody 3.1 MB of download, the tables for unwinding, for a case that nobody has had yet.

**A goal** (`/goal for 2h max $3 all tests pass`) goes on round after round. After each answer the agent says whether it is open, reached or impossible, and our exit codes decide whether "reached" counts: a check has to pass after the last change, and after the goal was set or taken up again. When no command can show it, the goal ends as reached without proof, and says so. When another round follows although the agent called it reached, a line says why. The line the agent ends its answers with is for the program, and the screen leaves it out. It rests at its budget ($10 unless the person writes another), its time (8 hours), an interrupt, a failed round, or after three rounds in a row that brought nothing new: no change that stayed, and no check with another result than before. One that only waits, such as for a deploy, ends that way too, and its last line names `/loop`. It also rests when a turn before its next round is stopped or fails. `/goal go on` continues it, also after a resume, and what was spent still counts. `/goal clear`, `/goal resume` and the like mean what they mean in other agents, and never set a goal. The goal goes along with every round word for word, and gives no rights. On the screen a row above the prompt shows the round and the time against its limit; `/goal` alone shows the whole goal, and `/goal stop` stops it, as Esc does. What it costs stands there only for somebody who wrote a budget: ours is named when it is reached. When it ends or rests, a line says why, and how it goes on.

**Prompts that come by themselves.** `/loop 5m …` sends a prompt again after each pause, `/loop …` lets the agent name the next time, and `/schedule 17:30 …`, `in 2h …` and `daily 9:00 …` plan one. None comes while another turn runs. They go by the clock on the wall and the time zone they were made in: one that was missed because the computer slept comes once, late, and says so. A budget in dollars needs the price of the model. When that is still on its way, the first request waits for it; without one nothing is sent, and the reason says so and names the setting. Each has a budget and an end: $5 and a day for a loop, $5 and 30 days for a daily one, or what the person writes (`/loop 5m for 2h max $3 …`). With `-p` both are said before the first round; on the screen the end is, and dollars only when the person wrote them. Nobody may be looking, so what would need a question is refused. A loop also ends with an interrupt, a failed round, or the session. Nothing comes after the program has ended: the others are still there after a resume, and one that was due meanwhile is named and doesn't start. A copy of a session takes none along, and neither does an imported file: a prompt comes only in the session it was planned in. A line says when one is planned, comes, or comes no more, and calls it by its prompt. While a loop runs and there is no goal, a row above the prompt names it, with the time of its next round. `/schedule` alone lists them, `x` there or `/schedule stop 1` takes one away, `/loop stop` ends the loops, and so does Esc, also while nothing runs.

**A swarm** (`/swarm <job>`) is several agents on one large job. **The program runs the schedule, not a model:** models plan, write and review; code starts workers, sees them end, joins their work, runs the checks and counts the money. So nobody has to remember to wake anybody.

1. The lead, on the person's model, reads the project and proposes tasks: a goal, the files it alone may change, the command that proves it, and what it comes after. The program refuses a plan in which two tasks that can run together own one file, a task that writes has no check, or tasks wait for each other in a circle. The lead gets five tries. Fewer than two parts that can be checked apart: one agent should do the job, and the person is told. A session that can't run commands or doesn't know the price of a model gets no swarm.
2. The person sees the plan, can change it, and starts it. No tool of a model leads there.
3. Each worker that writes gets a copy of the project, uncommitted changes included, in a Git repository of our own beside our data (`…/blinkcode-swarms`). The person's repository and folder are only read. Workers use the cheap model, only the tools their task needs, and may change only the files of their task. An edit there asks nobody. A rule about a file of the project holds for the same file in every copy, and a question names the worker. Four write and eight read at a time, up to 64. The first starts alone until its answer begins, so that what all of them read first is in the provider's cache.
4. Finished work is joined one piece at a time, and its check runs on the joined result. It stays only when the check passes, it changed no file of others, and no test was removed or switched off. Else it goes back to its worker once with the exact output, then to a fresh worker, then to the lead's model. Then the task has failed, and what doesn't depend on it goes on.
5. When all have landed, a fresh reviewer on the lead's model reads the whole change once. What it finds, or a failing check of the whole, becomes one more task for the lead's model.
6. `/swarm apply` puts the result into the project, as one change that undo takes back, unless a file changed there meanwhile. `/swarm discard` deletes the copies, and says first what would be lost.

Workers share one board: short facts, and ways that lead nowhere. Each reads what is new before its next step. There are no private messages.

A swarm has one limit, $3 unless the person says otherwise, for planning, workers, retries and review together. From 80% on no task starts for the first time; at 100% the swarm pauses with everything kept. Every step is an event of the session, so after a crash it goes on where it was, and nothing that landed runs again.

**Not proved yet:** whether a swarm is faster or better than one agent. Until there are measurements, nothing here says so.

**Limits** count model calls for one prompt, and dollars and tokens for the whole session. The most a call can cost is set aside before it is sent, and no answer may be longer than the rest pays for. So agents that work side by side can't cross a limit together. Without a known price a limit in dollars for a session refuses to start. When the credits of a plan pay, they take 3.33 times the provider's price and at least 0.1 credits for a call, and that is set aside; the answers of the gateway correct what a credit counts. With a limit in dollars, the first call asks the account what is left: a call that could empty the AI balance counts as paid by credits, because they take over in the middle of it.

**By how much a limit can be passed:** usually by a part of one call at most, and only when something wasn't known before it. A key that may not read the balance doesn't say who pays, so the first call can take 3.33 times of what was set aside for it. Calls that are on their way at the same time in one session don't count on the same balance, but other programs on the same account aren't seen: when they empty it meanwhile, each call that is on its way here can take that much. After the next answer it is known. And a provider can count more tokens in what it reads than we did.

**Limits for a day and a month** hold over all sessions of this computer together. Their sums are in `spending.json` in the data folder, which every program changes under a lock: what a call costs at least and at most is written there before it is sent. While it runs, the limits hold the most, and a call that has to wait for that says so; Esc ends the waiting. Each program keeps a file locked for as long as it lives, so the others know at once when one was killed. Then the least counts as spent. Where the disk knows no locks, that takes ten minutes. Only calls that have ended are shown as spent. A person is told at 80%. At the limit the turn ends before the next request and says until when it holds; a command that runs is not stopped. The work goes on where it stopped, on a new day or with a higher limit in the settings, which counts at once. Days follow the clock of the computer. What is written down for a later day counts today too, so changing the clock wins nothing. A call without a known price is said to be uncounted; with a limit of the company it isn't made. A run that shall leave no file (`--no-session-persistence`) writes its sum only when there is a limit. A model that costs nothing goes on. `/usage` says which agent and model spent what, and what of it was there because of a skill or an MCP server. It is made from the events of the session, so it still adds up after a resume.

**The cost of a set-up.** `/context` shows all that fills the window, and says how many tokens the person's own instruction files, MCP servers, notes and list of skills add to every request, when that is a thousand or more. Nothing says it unasked.

**Commits** follow the project: the model sees the state of the repository and its last five subject lines, and which line to put at the end of a commit message and a pull request (`attribution`; empty text means none).

**A setting without an effect says so.** Whoever sets one that does nothing yet reads "`x` has no effect in this version", among the notes of `/doctor`. A test compares every setting of the schema with the code: one that nobody reads has to be on the list in `crates/config/src/effect.rs`, and one that is read must not be.

**What is said unasked.** At the start and in a conversation only two kinds of things speak up: what stops the work, and what changes what is allowed, such as a mistake in a file that takes away a protection, a setting that should close something and doesn't, or anything in the company's file. A hook at `PreToolUse`, `PermissionRequest` or `UserPromptSubmit` is such a protection: one that is left out, has a misspelled event or did not work is named, once in a session. Why it did not work, with its exit code and its words, stands in `/doctor`. All other notes about files and settings are one line on the start page, "3 things to check in your setup · /doctor", and servers that wait for somebody are another, "4 servers need a sign-in, 3 don't work · /mcp". `/doctor` shows what doesn't work and nothing else, each thing once; `/status` shows what holds in the session. It is no part of the conversation, so it goes with the first prompt, and a conversation that is taken up again doesn't have it. A key in the head of a skill, an agent, a command or a rule that we don't know belongs to another program and is no mistake: `blinkcode doctor` mentions it, and nothing else does. What a hook told the model opens with the prompt it came with (`ctrl+o`, then `enter`) and stands in `/hooks`. Paths begin with `~`. Without a screen (`-p`) there is no `/doctor` to ask, so each note is a line on standard error.

**A question on the side** (`/btw`) is answered from the conversation as it is, while the work goes on. No tool runs for it, and neither the question nor the answer becomes a part of the conversation. The agent kind `fork` begins with a copy of the whole conversation, byte for byte, so the provider's cache counts.

**Commands of the person** (`!` at the screen) run as in their own terminal: outside the sandbox, without a question, without hooks and rules, and without our keys. They work beside a turn and never start one. The next request has the command and what it printed. Only an interface with a person at it can send one: the type for it can't be read from a line that another program wrote.

**One thing alone** can be stopped, or left to go on in the background: a command of the person, a call that runs, or an agent. The turn goes on, and what was left behind reports when it is done. When the person writes while the model waits for agents, these are left behind by themselves, so that nobody waits for an agent to be heard.

**Interrupting** takes effect at once. A tool gets two seconds to clean up. Messages the model had not read go back to the person; what they type next starts the next turn.

**A session never ends because it got too long.** Compaction first clears old tool results, all but those in the newest fifth, when that brings the conversation below 60% of the limit. Otherwise the model writes a summary. The limit is 90% of the context window, or the size the model's profile or the person sets, and always leaves room for an answer. The summary is asked for at 85% of the limit, while the work goes on.
- **The program carries what must not be lost, and no model retells it.** The conversation then begins with one record: the instructions as they are on the disk now, the person's own messages word for word, the summary, the plan, the to-do list, changed files, skills in use, what still runs in the background, and which agents are done and can be asked more. When the person's messages have no room, their rules ("don't push") stay word for word, then the first message and the newest, and the record names the file with all of them.
- **What the model has not read yet is never summarised away.** Results that arrive together share half of what the instructions and tools leave free. The longest are shortened first.
- **One thing larger than the window** (a message, a pasted text, a file, an instruction file, a description of a tool) keeps its start and its end. The whole is in a file the model can open, and the person is told how much was kept back. Of a message that is too long the model gets about 8,000 tokens, because it can read the rest where it needs it. What fits is never cut.
- **A cleared result names the file with what a command said.** Only `Read`, `Grep` and `Glob` are ever asked for again: nobody runs a migration twice to see its output.
- **A summary that fails** changes nothing while there is room. Without room the program lists the last steps itself and the session goes on. After three failures in a row no more are paid for.
- **A smaller model** gets a summary written by the one that has read the conversation.
- **A provider that refuses a length** without saying what it takes counts as having a window a quarter smaller from then on, and so does one that cuts two answers at the same place.
- The screen shows the summary, and the session file keeps the full history. When the context is full again with the very next call after making room, three times in a row, the turn stops and names what fills it.

**A loop** (the same call with the same result three times) changes what the model is told. It never ends the turn by itself.

## Tools

Names and arguments follow what models were trained on, so rules, hooks and agent files written for other tools work here.

| Tool | Arguments |
|---|---|
| `Read` | `file_path`, `offset`, `limit`, `pages` |
| `Write` | `file_path`, `content` |
| `Edit` | `file_path`, `old_string`, `new_string`, `replace_all`, or `edits: [{old_string, new_string, replace_all}]` |
| `NotebookEdit` | `file_path`, `cell_id`, `new_source`, `cell_type`, `edit_mode` |
| `Glob` | `pattern`, `path` |
| `Grep` | `pattern`, `path`, `glob`, `type`, `output_mode`, `-i`, `-n`, `-A`, `-B`, `-C`, `multiline`, `head_limit`, `offset` |
| `Bash` | `command`, `timeout`, `description`, `run_in_background`, `wake_on`, `wake_after`, `tty`, `unconfined_reason` |
| `BashOutput`, `KillShell` | `shell_id`, `filter`, `input`, `timeout`; `shell_id` |
| `WebFetch`, `WebSearch` | `url`, `offset`; `query`, `allowed_domains`, `blocked_domains` |
| `TodoWrite`, `AskUserQuestion`, `ExitPlanMode` | the forms in `protocol` |
| `Task` | `description`, `prompt`, `subagent_type`, `model`, `run_in_background`, `isolation`, `resume` |
| `Skill`, `ToolSearch` | `skill`, `args`; `query` |
| `CallTool` | `name`, `arguments`: runs a tool that is not in the list |

- **Forgiving, never guessing.** Known other names of an argument are accepted (`path`, `cmd`, `old_str`), and numbers written as text. An unclear edit fails and says what would make it clear.
- **An edit looks for the exact text first.** If it is nowhere, line ends, typographic quotes, spaces at line ends, the indentation of a whole block and copied line numbers may differ, in that order. Two possible places at any step are an error. A model profile can switch to `EditForm::Anchors`, where `Read` shows lines as `12:k3f|text` and `Edit` names them, or to `EditForm::Patch`, where GPT models get `apply_patch` instead of `Edit`.
- **An error teaches.** It says what was wrong, what the arguments are, and what to do next.
- **Results are limited.** The start and the end are kept, the whole goes to a file, and the result says where.
- **No command is lost to a time limit.** One that takes longer goes on in the background. The model is woken when it ends, on a line it asked for, or after a time, so it never has to ask again and again. A run without a person waits for the commands the model sent there itself, for ten silent minutes at most. **What a shell would leave running, it leaves running:** something a finished command left behind (`&`, `nohup`), and such a command that never said anything. What they print from then on goes to the file with their output. From then on nothing limits how large that file gets, and nothing searches it for keys. With `--no-session-persistence` there is no such file, and the output is lost. A line and `left_running` in the result name each, and how to end it. One that only took too long ends with the run. **When a session goes on,** the person and the model hear which background commands ended with the program, and which a run left running that nobody watches any more. `cd` holds for the next call and for relative paths in every tool.
- **Nothing waits for a person who can't answer.** Commands have no input. A program that needs an answer runs with `tty`, and `BashOutput` types into it.
- **Web search** goes through the Blink account. With a key in `TAVILY_API_KEY` or `BRAVE_API_KEY` that service answers when Blink's is at its limit, or when no Blink account is used. A Blink key is never sent to another service.
- After an edit the model gets a short diff and, in a folder where nothing waits for a yes, the new errors a language server finds. Only servers the person has installed are used, and they are confined like commands.
- **An edit is laid out before the model reads it again**, in a folder where nothing waits for a yes: with `gofmt`, `rustfmt` in a Cargo project, and `ruff`, `black`, `prettier` or `biome` where the project has settings for them. `formatters` in the person's settings names another by the ending of the file, or switches one off. A file that wasn't laid out before stays as it is, because a change of one line should not touch all others. Nothing is ever downloaded. One that takes more than 5 seconds is off for the rest of the session, and the result says so once.

## Permissions

`Access` in, one of allow, ask or deny out. Order: company deny, any deny, company ask, any ask, allow rules, the mode's default. Rules look like `Bash(git status:*)`, `Read(./secrets/**)`, `Edit(src/**)`, `WebFetch(domain:example.com)`, `mcp__server__tool`.

- **A shell command is read, not matched as text.** Every part of a chain, pipe, substitution, loop or function is judged with the words the program really gets, and so is what `env`, `xargs`, `find -exec`, `sh -c` and the like start. Our reader accepts what Bash, Zsh and `sh` read in the same way and asks about the rest. A function counts when it is defined once and in the outer list; with two meanings, or one only in a branch, a loop or a pipe, the line is a question. So is one that sets a variable the shell calculates, such as `OPTIND`, to anything but a number. A variable has a known value only when all of these shells agree on it; after a trap, a `return` or an option that one of them doesn't know, it can be anything. A permission never covers a command that has the name of a function of the same line among its words.
- **What each command does stands in [a table](../crates/permissions/src/commands.txt)**: which options only read, which write or start something, which arguments are files. An option that isn't there makes the command one that can do anything.
- **Files in a command are judged like those of the file tools**: arguments, options, `>` and `tee`. Symlinks, `..`, `~`, patterns, capital letters and Unicode are resolved first.
- **What was allowed is what is opened.** A command in the background could put a symlink in the place of a file after the yes. So `Read`, `Edit`, `Write`, `Grep`, `Glob` and what you name with `@` go to the real place that was judged, and follow no link on the way. (On Windows, where no command is confined yet, the path is only compared once more.)
- **Reading** is free in the project, in the temporary folder, and where nothing personal is: the system, toolchains, and the sources that package managers keep. So are the files of a skill or plugin that is on, but not its keys, not one that a project links to outside itself, and never a home folder or a place with logins, whatever has a `SKILL.md`. Anything else of a person is a question, for every tool alike. Keys and logins are refused unless a rule names the file, and in the project files such as `.env` are a question.
- **Always a question, whatever a rule says:** changing `.git`, `.blinkcode`, `.claude`, `.agents`, `.vscode`, `.mcp.json`, shell start-up files and others that decide what runs; and deleting a disk, a home folder or a project, in `bypass` too.
- **A project can name programs for commands that only read**, and it can come from anybody: `core.fsmonitor` or `diff.external` in `.git/config`, a `rustc-wrapper` in `.cargo/config.toml`, a `path:` in `.tool-versions`. We read these files first. When one names a program, `git status` or `cargo tree` can do anything, and the question names the line. Settings of yours in the home folder don't count, and neither does a rule you gave for all projects.
- **What destroys a lot asks**, unless a rule names just that: `Bash(git push --force:*)` does, `Bash(git:*)` doesn't.
- **A rule for a command** covers its words. It doesn't cover another program that an option starts, a variable such as `PATH` before it, where its output goes, or a word nobody can know before it runs.
- **"Don't ask again"** offers one rule, and only when that rule would have allowed exactly this call. Never for an interpreter or a program that starts others.
- A misspelled refusal counts as the one that was meant. When that isn't clear, every call is asked about until it is corrected. A misspelled permission allows nothing. A tool's name counts in any case, and so do the names Claude Code has for the same tools (`Agent`, `MultiEdit`, `TaskCreate`, `TaskStop`). A refusal or a question for a tool that nobody has does nothing, and that is said.
- What a person would call needless is no question in the sandbox. `uv run`, `go mod tidy`, and `npx` with a program of the project start there without a network; when they fail because of that, the model hears which host they wanted, and only then somebody is asked. `rm -rf` of `__pycache__`, `.pytest_cache`, `.mypy_cache`, `.ruff_cache`, `.venv`, `node_modules`, `target`, `dist`, `build`, `.next` or `.turbo` runs when the folder is in the project, Git ignores it and tracks no file of it, it holds no repository, no link leads there, and its name is known before it runs. `__pycache__` needs no list of Git when it holds nothing but bytecode. In the folders for temporary files `rm -rf` runs for what a command of this session made: written out in full, no link, the person's own, and younger than the start of that command; or when nothing is there and before it in the line stand only commands that read or make plain folders and files. `find`, `fd` and `rg --files` may look for names outside the project as long as nothing but names comes out and no other command gets them. `kill` runs for what the same line has put in the background (`$!`, `%1`).
- PowerShell and cmd: harmless commands with plain words are known, everything else is a question.
- The question shows exactly what will run. If what the yes would open changes before the command starts, it is asked again.
- **A hook can answer a question, except one:** deleting a disk, a home folder or a project takes a person.
- In `auto`, a rule that lets anything run, such as `Bash(python3 *)`, or any file be changed, such as `Edit(//**)`, doesn't count, because then nothing would be left to judge. What leaves a question open comes with facts: the real words of each command, the files, the other computers, and the scripts it runs with a sum of what is in them.
- The folders that are open are looked up once, when the session begins. A command that puts a link in the place of one opens nothing with it.
- `Grep` and `Glob` leave out what a rule refuses, wherever it is, and `Grep` leaves out files with keys unless the call names them.
- A rule that is added or taken out in an editor counts at the next call. So does a place in `sandbox.readOnly` or `sandbox.unreadable`.
- `sandbox.readOnly` keeps a place as it is, and `sandbox.unreadable` keeps it from being read. No command in the sandbox gets through, whatever it says, and no formatter. A command that names such a place is refused with the reason. `Edit` and `Write` ask before they change a read-only place, and `bypass` doesn't let them. Outside the sandbox nothing keeps such a place, so while there is one, only a person says yes to a command there that does more than read, in `bypass` too.
- `sandbox.readable` opens a single place where keys and logins are kept, such as `~/.aws/config`: for commands in the sandbox and for `Read` and `Grep` alike, and never for writing. A file with keys that is named there itself is no question any more. One in a folder that is named still is. `sandbox.network.unixSockets` lets commands talk to a program outside. Both open something, so they count only in your own settings and the company's, never in a file of a project. What `sandbox.unreadable` or a rule closes stays closed, and so does our own folder.

**What each mode does with a command**, after refusals, questions and permissions:

| Mode | Changes a file it names | Can do anything, and the sandbox holds it | The same without a sandbox | Needs to leave the sandbox |
|---|---|---|---|---|
| `default` | asks | runs | asks | asks |
| `accept-edits` | runs in the project | runs | asks | asks |
| `plan` | refused | runs, and can write only in a temporary folder of its own | refused | refused |
| `auto` | runs in the project | runs | asks | asks |
| `dont-ask` | refused | runs | refused | refused |
| `bypass` | runs, where the sandbox lets it | runs, still in the sandbox | runs | runs, unless another part of the line would go with it |

Commands that only read run in every mode. **Nothing leaves the sandbox without your yes.** Only a rule that names a command which can't work inside answers for you, such as `Bash(docker ps:*)`, or `bypass`.

**`bypass` takes away the questions, not the sandbox.** Nobody said yes to a place there, so none is opened: `rm -rf ~/Documents` fails, and keys and logins stay shut for `Read` as they do for `cat`. The model can then ask to run it outside with a reason, which `bypass` answers with yes. Without a sandbox, as in a container, nothing holds it.

**Files that your rules refuse are hidden from every program**, wherever they are in the project. We look through up to 6,000 folders with 300,000 files for them before a command, without `node_modules` and `.git`, and say so once when there are more. Only folders that changed are read again, so this takes about 2 ms in a project with 100,000 files, and a file that has just appeared is found too.

**What the sandbox holds isn't everything.** A program we don't know, such as `./build.sh`, runs in the sandbox without a question. It can change any file in the project except the protected ones, and read files outside the project that aren't keys or logins. Undo brings the project back.

**The sandbox is on by default** on macOS (Seatbelt) and Linux (bubblewrap with seccomp): write inside the project, `/tmp` and a temporary folder of its own, no network, and keys and logins can't be read. [What it covers and what it doesn't](sandbox.md). Where it can't be enforced the program says so and asks for each command that isn't known to only read. A command that fails because of the sandbox can ask to run outside it, with a reason.
**The sandbox is on by default** on macOS (Seatbelt) and Linux (bubblewrap with seccomp): commands write in the project, in added folders and in temporary folders, have no network, and can't read keys, logins or our own data. [What it covers and what it doesn't](sandbox.md). A confined command needs no question. One that needs more gives a reason and is asked about, and so is every command that isn't known to only read, where nothing can be confined or the person has switched the sandbox off.

- **Every mode keeps the walls.** `bypass` takes the questions away: a command that gives a reason to leave the sandbox runs outside without one, and any other slip, such as `rm -rf ~`, still does no harm. In `plan` a command writes only to its temporary folder.
- **Variables:** a command gets the person's variables without those that look like keys. `env` in the settings adds some, for commands and hooks, and `"DATABASE_URL": "${DATABASE_URL}"` lets one through on purpose. Only the person's and the company's settings can take a value from the environment that way, never a file of the project. **What a file of the project sets counts only in the sandbox,** and so does what a hook of the project or of a plugin exports. No hook gets it and no command outside, whose result names what it didn't get. A value can lead to a script or a whole folder of programs, such as `PATH` or `PYTHONPATH`, and the agent can change both after the person has looked at them.
- **A run says what holds its commands.** The first line of `stream-json` has `commands`: `sandbox`, `outside` when they run without walls, which holds for those that only read, for what a rule allows, and for the others after a yes or in `bypass`, or `none` when no command runs. For the last two `commands_because` says why. The status line of the screen shows "no sandbox" where there is none, in every mode, and nothing otherwise.
- **`sandbox.allowUnconfined: false` holds in every mode.** Then nothing runs outside, whatever the reason. A company can force it.
- **One function decides it:** `Walls::confinement` in `crates/cli/src/session/walls.rs` makes every `Confinement` from the mode, the folders and the settings. Nothing else does. A sandbox that can't be built ends the call, and nothing is tried without it.
- **The next command can read what a result points to.** The whole output of a command goes to a folder of its own in the session's data. That folder is open to commands, and what lies beside it stays hidden. Since commands can write there, we only make new files in it and follow no link. One output grows to 2 GB at most, and all of them together to 5 GB. What is over that goes from the session that takes the most, its oldest first, so no session costs another one its outputs. A tenth of the disk, and at most 5 GB, always stays free: then the rest isn't saved, and the result says so.

**The mode a session starts in** is `acceptEdits` when three things are true: nothing in the folder waits for a yes, commands are confined here, and undo is on. Then an edit can't run anything outside the sandbox and can be taken back, and a question at each one would only teach people to say yes. Otherwise it is `default`, and always in the home folder, in one above it and at the root of the disk. The command line, the settings and the company's limits come first. Whether commands can be confined is tried out at every start. When it worked the last time, with the same version, kernel and `bwrap`, the session doesn't wait: if the trial then fails, it goes back to `default` and says so. A failure is never remembered. The screen shows no mode until it is known.

**Programs that run by themselves after an edit,** language servers and formatters, run where nothing waits for a yes, and in the sandbox. Where there is none, only those run that the person named in their settings; in `bypass` all of them do.

**Trust.** Before a new folder is trusted, nothing from it runs: no hooks, MCP servers, plugins, status line or environment settings. Its allow rules and everything else that opens something up wait too, while its refusals count at once. The person sees each thing and what it would do. Trust is for one repository, not for others inside or around it, and for what was there: a hook that arrives with the next pull asks again. The home folder is trusted for one session at most.

**Trust covers what runs, not only the line that starts it.** When a hook, an MCP server, the status line, a helper or a variable names a file of the project, the yes is for that file with the content it had. That includes the script of an interpreter, `package.json` and the script behind `npm run`, and what those scripts start or import in turn. If one changed, that one command is held back, and the question shows the old and the new text. It makes no difference who changed it, the agent included, or whose settings name the command: your own `npm run lint` hook asks in a project it hasn't run in. The files are read again right before each start and compared once more right after it. In the code a start takes a `Cleared`, which only this check can make and which is used up by the start, so a new place that forgets the check doesn't compile. A refusal carries the whole question, with the old and the new text, so whoever shows it reads no file again and can start the command by itself after the yes. Where a line doesn't tell what it runs, as with `make` or `$TOOL`, the question says so.

**In the build of a pull request** its author gives no orders. Settings, `.mcp.json`, instructions, rules, skills, agents, commands and styles of the project are read from the base branch, out of Git and not from the checkout. When the base branch isn't there, they are left out. The output says which it was, and names the files of the pull request that were not used. A hook of the base branch whose script the pull request changed doesn't run, whatever anybody says yes to. The usual CI systems are recognised by their variables. **On GitHub every other build but that of a push goes by the commit that started it,** because a comment, a timer or a hand often starts a workflow that then checks out a pull request. When something else lies in the folder, the orders come from that commit, and from nowhere when it isn't there. A build of GitHub's merge queue goes by the branch it merges into, in every CI system and also when a push started it: the commits on the queue's own branch aren't merged yet. A deployment names no commit that is surely the project's, so nothing counts there. `BLINKCODE_PULL_REQUEST_BASE` names the base branch where nothing says it, also for a workflow that works in another repository than its own.

**Company policy** is `managed.json`, then `managed.d/*.json` in order of name. Device management can deliver the same settings: on macOS a configuration profile for the preference domain `new.blink.blinkcode`, with the same keys or with JSON in one key `Settings`; on Windows JSON in the text value `Settings` of `HKLM\SOFTWARE\Policies\Blinkcode`. It holds settings nobody can change, and under `policy` limits: models, providers, zero data retention, permission modes, sandbox, MCP servers, plugins, spending, versions. Several sources only ever add limits. **With `policy.companyRulesOnly`** only the company's own rules allow anything: not those of the person's or the project's files or of the command line, whenever they were written, not a "don't ask again", which isn't offered then, and not the yes of a hook that isn't the company's. A person can still say yes to each call. What a mode or the sandbox lets run without a question is no rule and stays: `deniedModes` takes modes such as `bypass` away, and `sandboxRequired` leaves the person nothing that opens the sandbox. With `policy.rulesFrom` a file of the company names an https address with more rules in the same form. They are fetched before anything starts and again every hour. When they can't be fetched they hold for `policy.offlineHours` (72 unless the company says otherwise), and every start says until when; after that, and before they came once, nothing starts. A clock that was set back wins no time. `BLINKCODE_POLICY` can name one more folder, a program that starts us can pass a policy, and `HKCU\SOFTWARE\Policies\Blinkcode` is read too: of these only the limits count as the company's, and other settings count like environment variables.

## Driven by another program

`blinkcode app-server` runs sessions for another program, with one JSON object a line on standard input and output. It never opens a port.

- **The messages** are in [host.rs](../crates/protocol/src/host.rs), with an example. What happens inside a session is a `Command` or an `Event`, the same as everywhere. The first message names the version, and both sides must mean the same one. New kinds of events don't change the version: a client skips what it doesn't know.
- Several sessions run side by side, each under a name the client chose. One can start new, go on with an old one, or go on with a copy.
- **What needs a yes is asked of the client.** It is a no when nobody answers before the end, and at once in a session opened with `unattended`.
- A client that hangs up ends its sessions, with their commands. So does one that stops reading.
- A message with a mistake is refused with the reason, and everything else goes on. A field nobody knows in `open` is a mistake, because it could be the one that protects something.

`blinkcode acp` is the same for editors, in the [Agent Client Protocol](https://agentclientprotocol.com) version 1.

- An editor opens, loads, resumes, forks and closes sessions. Prompts may hold text, pictures, links to files and attached text. A link to a file is read inside the person's rules, like `@file`.
- **An edit is shown as a difference**, with the question when there is one. Everything but a yes is a no, also a closed window.
- The modes offered are those the session may change to. What a session holds back, such as hooks of a folder nobody trusts yet, is said at its start.
- Nobody signed in is an error the editor knows. It then starts `blinkcode acp --login` in its terminal.
- Zed 1.33 opened a session, showed an edit and its question, and took the yes. In its settings: `"agent_servers": {"blink-code": {"type": "custom", "command": "blinkcode", "args": ["acp"]}}`. Other editors were not tried.
- Not there yet: the MCP servers an editor sends along, which is said when it sends some, and questions with choices, which the model asks in its answer.

## MCP servers

- One set of connections for the whole program: agents share it. The first request waits a second at most for servers that start. The model is told which are slower, and `ToolSearch` or a call to one of their tools waits for them: most servers start through `npx` or `uvx`, which takes longer. In a run, `--mcp-config` adds servers. A server starts after the first frame, and on its first use once its tools are known. One that fails is alone in it, says why in a sentence, and can be restarted by itself.
- **Before a server from the project folder runs**, the folder is trusted and the person has seen its exact command or address. A changed entry is asked about again. `mcp add` counts as the answer.
- **A server of the person works in every project and asks nothing.** It starts in a folder of its own in our data folder, which no command of a model can write to, and no program is found by its name in the project. It learns the project as a root and in `CLAUDE_PROJECT_DIR`. Only its entry can say otherwise, with a `cwd`, or a word that begins with `.` or `..` as a folder, such as `./server.js`: then it starts in the project and waits for its yes. What lies in the project never decides that. A server that Claude Code keeps for one project belongs to that project. A program that `npx` would take from a folder above is looked at like any other file a server runs.
- **Before every start**, restarts included, the files its program or header command runs are checked too. A server with a new or changed file is held back and shown with the difference; the others go on.
- A server that is a program gets the variables every program needs and those its entry names, no others.
- Its tools are `mcp__server__tool`, up to 64 characters. A tool whose description changed is held back until the person has read it. Unknown arguments stop a call: a misspelled `dryRun` must not become the real thing.
- Names, descriptions and results are cleaned of hidden characters. A long result keeps its start and end, and the whole goes to a file of the session. No other session looks there, and it goes when the session is deleted.
- **The list of tools is the same from the first request to the last.** It stands before the conversation, so one more tool in it would make the provider read everything again at full price. All built-in tools are in it, and the tools of servers as long as they take no more than a tenth of the context window and 5,000 tokens, or 25,000 with a model that reads again what it knows for at most a twentieth of the price: a search would only cost it time. Of more, and of what comes later, the model gets the names in a message, each with one line of the server's own words, in quotes and named as such: `ToolSearch` gives their arguments, of several at once, or says that a tool stands in the list already, and `CallTool {name, arguments}` runs them. Only the person's `alwaysLoad` puts a tool into the list above that limit, never the server's own wish. What a server adds, changes or takes away while a session runs is told at the end of the conversation. Without a server the two are not in the list, and the first one a person adds changes it once.
- **`CallTool` exists only on the way to the model and back.** An answer is opened as soon as it is whole, and a call is wrapped again when a request is written ([envelope.rs](../crates/engine/src/envelope.rs)). Rules, hooks, questions, events, receipts and the session file only ever have the real tool with its real arguments.
- A call has no total time limit unless its entry has one. `timeout` and `startupTimeout` are milliseconds; a number below 1,000 is seconds, because several servers print it that way. It ends after five minutes of silence, and goes on in the background after two minutes. It is never sent twice by itself.
- Tokens are in the system's keychain, each for one server at one address. A computer without a keychain gets a private file, and `mcp login` names it. A keychain that refuses is never passed by. A person can choose the file for a key with `mcp add --save-in-file`; a sign-in has no such choice yet. No request follows a redirect to another host.
- **A key in the entry of a server is never in a settings file.** `mcp add`, `add-json` and `import` put it where sign-ins are, and write `${secret:…}` in its place. The server gets it at its start, and only under the name and for the address or program it was given for. A reference counts in the person's own two files and nowhere else: in `.mcp.json`, in a plugin or in an import it was copied, and gets and deletes nothing. For the shared file a key is refused, with the line that names a variable instead. A key that an earlier version wrote into the person's own two files is moved at the next start. `.mcp.json` and other files are left alone, and `doctor` names them.
- `blinkcode mcp` adds, lists, tries, removes and signs in to servers, and takes over those of other tools. `mcp add name npx -y server` works without the `--` too, as many servers print it. It starts each server for `list`, so the state is the real one, and `get` exits with 1 for one that doesn't work.
- **`/mcp` offers the servers other tools on this computer have**, each once, the tool used most first. Their files are only read. Ticked at first is only an address of the person's own that nobody on the way can listen to. A program is shown with its whole command, and never ticked; neither is what the project's folder brings, or a second server with a name that is taken. The yes counts for what was shown: an entry that changed since is refused by its name. A key is copied to where keys are kept, and never shown. Sign-ins of other tools are not read. Somebody without servers anywhere gets five addresses of their makers. The first start names in its one line what other programs have, settings and servers together, and where to go.
- `blinkcode mcp serve` offers our tools for files and the web, and none that run commands. Every call goes through the same hooks and rules as in a session, by the same code. The permission mode is `default` unless the command line says otherwise.

## Files on disk

**Sessions:** `sessions/<project>/<id>.jsonl`, one [`Event`](../crates/protocol/src/event.rs) a line, only ever added to. The first line names the format version. A half-written last line is skipped and reported; a damaged line costs only itself. Texts over 8 KB leave the line for a compressed file beside it (`<id>.big`) and are read when they are shown. Names and tags are in `<id>.meta.json`, so they can change while the session is open elsewhere. One program writes a session at a time; another can read it or fork it. SQLite holds an index for lists and search. It is made from the files, and made again in the background when it is missing or damaged; lists work meanwhile. Prompts, answers and names are searched, not thinking and not tool output. A deleted session leaves lists and search at once, and its files go after 30 days.

**Sessions of other agents** are read from where they keep them (Claude Code, Codex, OpenCode) and never changed, not by one byte, also while their program runs. Bringing one in makes a session of ours with the same events as if it had happened here. What we don't know is kept as text.

**Going on.** A session comes back with its model, effort, mode, to-do list, plan, goal and prompts still to come. The command line comes first, and what it says is what the session has from then on. A mode that asks less than usual comes back only when the person had named it in this very folder and trusts it now, and the one without questions never does by itself. One that comes from another folder asks where to work, once. An imported file brings no mode: somebody else may have made it.

**What is open now.** Every open session has an entry in `sessions/.open/` that its file lock vouches for, so a crash leaves no ghost. `blinkcode agents` works out from the end of each file whether a session works, needs an answer, is done or was stopped, and with which last line. It reads only files that changed, and nothing at all as long as nobody looks.

**Taking over.** At a start without a task, the last session another agent had in this very folder is offered, when it is younger than seven days and was cut off. The card is worked out from its files alone and comes after the first frame. Nothing of it is sent before Enter. `v` shows the first request word for word. Keys are taken out before anything is saved, shown or sent. Esc starts fresh, and that session isn't offered again. Its mode, permissions and trust are never taken over: what is in it is text for the model. Reasons, prices and whether the other program still has it open are said when they are known, and are called unknown when not.

**Changes:** before a file is changed its old content is saved, once per content, compressed. A deleted file can't be read any more, so **the project is saved before a command that may write starts**, not after it. The first time takes as long as reading the project and happens in the background when the first turn begins; from then on only files whose size, time or number changed are read. Nobody waits for it: a command that only reads needs none, and any other waits 150 ms at most, before and after. Only one that destroys a lot, such as `rm -rf`, waits up to 10 s until the project was saved once; its row says so, and Esc ends the wait without running it. When that isn't enough the look goes on beside the command, and undo says that it doesn't cover all of what the command changed. A home folder, and every folder above one, is never gone through; there undo covers only our own edits. Files over 64 KB are cloned where the disk can share their space (APFS, Btrfs, XFS). After the command the project is compared, and what changed is recorded. The places that the sandbox of another session holds in the project for a moment are nobody's change.

**Going back** (`/rewind`, or Esc twice with an empty prompt) lists every prompt with what would go: how many files are different since, and how many prompts and answers. Choosing one shows the plan for it, file by file, and nothing has changed until the person picks the files, the conversation or both.

Undo and redo move files and conversation together, or either alone. They work without Git. A file that somebody else changed since is a conflict: it stays as it is unless the person says otherwise, and even then its present content is saved first.

**Work of the person during a command.** No system tells who wrote a file. So a file that changed while a command ran stays as well, and is named, when nothing speaks for the command: it was written a second or more after the start, alone, as text, and neither the command nor a list that programs keep has its name. When the terminal was in front all the time, nobody else can have written it, and nothing is asked.

**Git's own folder** is not taken back: a commit stays a commit. But when a command destroys the repository, undo brings back what is missing, with every commit, branch and stash. A second copy of the folder waits for that. It shares its objects with the first by clones or hard links, so it costs almost nothing. Where the disk can do neither, only up to 100 MB are copied, and a larger repository is not covered.

What a command does is covered for everything in the project, ignored files such as `.env` included, except:

| Not covered | Change it with |
|---|---|
| What Git did, and the folders of other version control | |
| Folders that can be made again (ignored, marked as a cache, or called like `node_modules`) with more than 2,000 files or 50 MB | `folder_files`, `folder_bytes`, `include` |
| Files over 10 MB where the disk can't clone | `command_file` |
| Files after the first 200,000 | `command_files` |
| What the person excludes | `exclude` |

They are named before the command runs and on the undo screen. Nothing can take back network requests, changes in databases and services, a `git push`, or files outside the project; the undo screen says that too. Old contents are kept for 30 days and up to 2 GB for each project, the oldest go first, and the screen says when a change is too old.

## Runs without the screen

`blinkcode -p "…"` prints the answer and nothing else. `--output-format json` prints one object at the end, `stream-json` every event as a line. The first line says what the session has: model, tools, MCP servers, skills, agents, plugins, and what could not be loaded. How it ended is in the exit code: `blinkcode --help` lists them, and they never change their meaning.

**Another program can drive a run** with `--input-format stream-json`: one command a line on stdin.

- `{"type":"user"}` is a prompt with a turn and a `result` line of its own. What comes behind it waits behind it.
- `{"type":"prompt"}` is read by the model as soon as it can, also in the middle of a turn. `interrupt` and answers take effect at once.
- With `--attended`, questions come as events and wait for an answer on stdin. When stdin closes under a question, the run ends with an error. Without it, what needs a person is refused, and the model is told.

**A run can do without** search, agents or notes (`--without`), and with `--bare` without everything the person or the project added. Settings, sign-in and the company's rules and hooks still count.

**A worktree** (`blinkcode --worktree fix`) is a folder and a branch of the session's own, beside the project in `<project>-worktrees/fix` and on `blinkcode/fix`. It starts from the commit where the person is. What isn't committed stays where it is, and the person hears of it. Without a name the first words of the task give one, and `#12` starts from a pull request.

- **The main folder stays as it is.** File tools refuse to change it, in every mode, and name the file in the worktree that was meant. Commands can read it and can't write, commit or switch there. A folder added with `--add-dir` is open.
- **What Git ignores** comes along when `.worktreeinclude` lists it, with its rights. Dependencies such as `node_modules` are copied, which shares the space where the disk can, or linked when `worktree.link` names them. The rest is named.
- **At the end** a worktree without any change goes, with its branch. One with a file without a commit, a commit that is nowhere else, a new file that Git ignores, or a change that Git was told not to look at (`--assume-unchanged`) stays, and a person at a terminal is asked. Commits stay on their branch in any case. A worktree in which another session works, or that is locked, is left alone. What a killed session left goes at the next start, if nothing is in it.
- **The same name leads back**, and so does `--worktree` with `--resume` or `--continue`. When the worktree is gone or in use, the session goes on in a new one, and the person and the model hear of it.
- **Making one runs nothing** that came with the repository: no hook, and no filter before the folder is trusted. The settings of the repository don't change, except with `worktree.only`, for which Git needs a line there.
- `blinkcode worktree list` shows them with what is in them and their size, and `blinkcode worktree remove` deletes one. Our notes about them lie in our own data folder, where no command can write, because a folder and a branch are deleted by what stands there.
- `worktree.base` is `head` or `fresh`, the main branch of the remote. `worktree.folder` is another place for all of them; only the person's own settings can name it.

**A review** (`blinkcode review`, or `/review` in a session) hands what isn't committed, a branch, a commit or a pull request to a fresh agent that can't change files. It gets the difference and, where there is one, what the author said it is for. Git and `gh` only read, and programs a repository names in its own configuration don't run before the folder is trusted. Findings end the run with exit code 11. Nothing is posted. In a session the report is an answer like any other, so the next prompt can speak of it. There `/review` lists what can be reviewed, each with its files and lines, and Enter on one is the yes; words behind the command are for the reviewer, and it starts at once.

**`/context`** takes the next request apart: our instructions, each tool, each server, each instruction file, and each tool call with its result. The parts add up to the count of the provider. Before the first prompt nothing was sent and nobody has counted, so it takes the request that would go out now, says "about", and names the servers that are still starting. Looking changes nothing about that request. On the screen it is a page: one bar for how full the conversation is, what fills it in at most seven groups with the largest things by name, and what can be done about it. `d` lists every part.

## The screen

- Full screen by default; `--inline` keeps to the terminal's own scrollback.
- The source text is the truth and rows are a cache. Finished blocks are drawn once per width. Only the last open block is parsed again while text streams.
- At most 60 frames a second, and none when nothing changed.
- Everything can be done with the keyboard, and `?` shows how. The mouse is a bonus.
- Color never carries meaning alone. `NO_COLOR`, reduced motion and a plain mode for screen readers are respected.
- Text from models, tools and files is cleaned of control codes before it is drawn.

## Tests

Every feature has a row in [parity.md](parity.md), and every known edge case one in [edge-cases.md](edge-cases.md). A test names the rows it proves, and what is proved is worked out from the tests, never typed.
