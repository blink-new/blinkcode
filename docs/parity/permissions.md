# Features of `permissions`

How to read this list: [parity.md](../parity.md).

## Modes

| ID | What a person can do or notice | What a test must see | Tier | Sources |
|---|---|---|---|---|
| F-0403 | A session starts in the mode of the flag, else of your settings, else in `default`; a project can't start itself in a looser one | Flag, settings and default decide in this order; a project file that asks for `auto` or `bypass` has no effect, and the screen says so | core | CC-035 CC-444 CC-565 CX-144 |
| F-0404 | In `default` mode, reading and harmless commands just run, and everything else asks unless the sandbox holds it | `ls` runs unasked; a write outside the project asks | core | CC-566 OC-082 |
| F-0405 | In `accept-edits` mode, changes to files of the project run without a question | An edit in the project runs, and one outside it asks | core | CC-567 |
| F-0406 | In `plan` mode nothing in the project changes until you approve the plan | An `Edit`, a `Write` and a command that writes all leave the project as it was | core | CC-549 CC-568 CX-093 OC-088 AG-041 |
| F-0407 | In `auto` mode, work in the project and in the sandbox runs, a second model judges the rest, and what can't be undone asks | The test command runs unasked; `git push --force` asks; a call the scripted judge refuses fails with its reason | core | CC-574 CX-007 OC-087 AG-059 |
| F-0408 | When the judge doesn't answer in time or answers nonsense, the action doesn't run | A judge that never answers ends in a question, or in a refusal when no person is there | core | CX-158 |
| F-0409 | Tell the judge in plain words what is fine and what never is, and see all of its rules | A sentence from the settings is in the judge's request, and the command that prints the rules shows it | common | CC-025 CC-340 CC-341 CC-606 CC-1059 CC-1060 |
| F-0410 | What you said in the conversation binds the judge: after "don't push" it refuses a push | The judge's request holds the sentence, and the push doesn't run | common | CC-571 |
| F-0411 | See what the judge refused lately and let one of those calls run once | The list has each with its reason; approving one runs it once, and the same call is judged again the next time | common | CC-607 CC-609 CX-118 |
| F-0412 | Broad allow rules such as `Bash(*)` don't switch the judge off | With `Bash(*)` allowed, a push still reaches the judge | niche | CC-570 |
| F-0413 | Get a proposal for the judge's rules from the project, and save only what you approve | The proposal is shown, and the settings change only after a yes | niche | CC-608 |
| F-0414 | In `dont-ask` mode everything that would need a question is refused | An allowed command runs, and one without a rule is refused without a question | core | CC-575 CX-005 |
| F-0415 | Run without questions by saying so with `--dangerously-skip-permissions`; refusal rules still count, and as root it only starts in a sandbox | A command without a rule runs, a refused one doesn't, and as root the start is refused | core | CC-036 CC-520 CC-576 CX-006 OC-003 |
| F-0416 | Change the mode with Shift+Tab or `/permissions`, and always see which one is on | The mode shown is the one the next call is judged by, each time; `bypass` is in the cycle only when it was allowed at the start | core | CC-037 CC-142 CX-092 AG-058 |

## Rules

| ID | What a person can do or notice | What a test must see | Tier | Sources |
|---|---|---|---|---|
| F-0417 | A refusal beats a question, and a question beats a permission, whatever file or line they are in | Refuse `Bash(aws *)` and allow `Bash(aws s3 ls)`: the command is refused, in both orders and from two files | core | CC-579 CC-580 OC-081 AG-060 |
| F-0418 | Write rules as `Tool` or `Tool(what)`, the way Claude Code does | A table of rules gives the documented meaning, and one that can't be read is named with its line | core | CC-438 CC-440 CC-441 CC-445 CC-581 |
| F-0419 | Give rules for one run with `--allowed-tools` and `--disallowed-tools`; a bare name takes the tool away | `touch` runs and `mkdir` doesn't; a tool that was taken away isn't in the request | core | CC-038 CC-039 |
| F-0420 | Offer only some built-in tools with `--tools` | With `--tools Read`, the request has only that one | common | CC-040 |
| F-0421 | Allow commands by their beginning, such as `Bash(git log *)` | `ls *` matches `ls -la` and not `lsof`; without a star only the exact command matches | core | CC-582 CX-156 |
| F-0422 | Each command of a chain, a pipe or a substitution needs its own permission | With `npm test` allowed, `npm test && rm x`, `$(rm x)` and `npm test` piped into `sh` ask | core | CC-583 OC-085 |
| F-0423 | A rule for a command also holds when it is started through `timeout`, `nice`, `time` or a variable, and never through a program that can start another | `timeout 30 npm test` runs under the rule for `npm test`; `watch`, `xargs sh` and `find -delete` ask | common | CC-584 CC-585 |
| F-0424 | Commands that only read run without a question inside the project, and where nothing personal is | `git status` and `cat /usr/include/stdio.h` run unasked, and `cat ~/notes.txt` asks | core | CC-586 |
| F-0425 | Files named after `>`, `<` and `tee` are checked like edits and reads | `echo a > /outside/f` asks although `echo` is allowed | common | CC-587 |
| F-0426 | A command that can't be read, or that is very long, always asks | An open quote, code in a variable and a line of 10,001 characters ask | common | CC-588 |
| F-0427 | Allow or refuse reading and editing by path patterns, relative to the file the rule is in, to home or to the root | A table of patterns matches as documented from each starting point; with `Read(.env)` refused, `sub/.env` can't be read by any tool, or by `cat` | core | CC-589 CX-153 |
| F-0428 | Who may edit a file may read it, and a file nobody may read can't be written | With `Edit(a)` allowed, `a` is read without a question; with `Read(a)` refused, a `Write` to `a` fails | common | CC-590 |
| F-0429 | Take single files out of a rule with `!` | With `Read(*.env)` and `Read(!sample.env)` refused in one list, only `sample.env` can be read | common | CC-591 |
| F-0430 | A link counts as the file it points to | A link in the project to a refused file outside it is refused, for reading and for writing | common | CC-592 |
| F-0431 | Allow or refuse web pages by domain | `*.example.com` matches `a.b.example.com` and not `example.com`; an address that leads elsewhere is judged again | common | CC-593 AG-052 |
| F-0432 | Allow or refuse the tools of an MCP server, all or one | With `mcp__a__*` allowed, a tool of `b` asks; with only `mcp__a__read` allowed, `mcp__a__write` asks | core | CC-594 CX-193 |
| F-0433 | Refuse single agents and skills by name | With `Task(explore)` and `Skill(deploy)` refused, both calls fail and others work | common | CC-595 CC-678 |
| F-0434 | Refuse a tool only with a certain argument, or tools by a pattern of their name | Refusing `Bash(run_in_background:true)` stops only background commands, and refusing `mcp__*` takes the tools of every server away | niche | CC-596 CC-597 |
| F-0435 | Keep the file tools inside the project in every mode, with one setting | With it on, reading or writing a file outside is refused, in `bypass` too | niche | CC-442 CC-443 |
| F-0436 | Start with no tool that runs a command or reads the web, and files only in the project: `--restricted` | `Bash` and `WebFetch` aren't in the request, a file outside is refused, and `bypass` can't be chosen | niche | CC-078 CC-1243 |
| F-0437 | Limit the folders a session may move to | With only `~/code` allowed, `/cd /tmp` is refused | niche | CC-598 |
| F-0438 | Rules work for PowerShell, its short names and any spelling | A rule for `Get-ChildItem` also holds for `ls` and `GCI` | niche | CC-599 |
| F-0439 | Ask from the shell what would happen to a command, and which rule decides | A refused command prints the refusal, the rule, its file and its line | niche | CX-032 |
| F-0440 | Work in more folders with `--add-dir`, `/add-dir` or the settings | A file there asks before, and is read and edited without a question after; a folder that doesn't exist is an error at the start | core | CC-041 CC-198 CC-439 CC-603 CX-009 |

## Questions

| ID | What a person can do or notice | What a test must see | Tier | Sources |
|---|---|---|---|---|
| F-0441 | A question shows the exact command or change and where it runs; answer with a number, a letter or the arrows | Each way answers; the command that runs is the one that was shown, to the byte; a command that changed since asks again | core | CC-169 |
| F-0442 | Say why with a no, or add a remark to a yes | The text is in the tool's result in the next request | core | OC-083 |
| F-0443 | "Don't ask again" writes a rule you can see and take back | The rule is in your settings of this project, the next run doesn't ask, and taking it out in `/permissions` makes it ask again | core | CC-600 CX-157 OC-084 |
| F-0444 | A question waits as long as it takes, and a key held down or typed ahead never answers it | Holding `1` while a question appears approves nothing; an answer after 30 minutes still works | core | AG-031 |
| F-0445 | When a command needs to leave the sandbox, the question shows the model's reason | The reason and the exact command are on screen before anything runs | core | CX-159 |
| F-0446 | Text typed into a program that runs outside the sandbox needs a yes too | The text reaches the program only after the answer | niche | CX-160 |
| F-0447 | See, add and take back rules in `/permissions`, each with the file it comes from | A rule added there is in the file it names, and one taken out during a turn makes the next call ask | core | CC-180 CC-601 |
| F-0448 | Get a proposal for rules from what you approved again and again | Only commands that read are proposed, and the settings change only after a yes | common | CC-230 |
| F-0449 | Confirm a dangerous yes with the fingerprint reader of a Mac | With the setting on, the call waits for the reader, and a cancelled one is refused | niche | CX-163 |
| F-0450 | Refuse whole kinds of questions, so that only the others are ever shown | With questions about MCP switched to refuse, such a call fails without a question and a command still asks | common | CX-143 |
| F-0451 | The model can ask for one folder or one host for the rest of the session | After a yes, commands write in that folder or reach that host, and nothing else, until the session ends | niche | CX-132 |

## Protection that no rule lifts

| ID | What a person can do or notice | What a test must see | Tier | Sources |
|---|---|---|---|---|
| F-0452 | Deleting the root, your home, the project or a parent of it always asks, in every mode, whatever a rule or hook says | In `bypass`, a scripted `rm -rf` of each of the four asks, and is refused when no person is there | core | CC-577 |
| F-0453 | Writing to Git's own files, shell start-up files, and settings of agents and editors always asks | `echo x > .git/hooks/pre-commit`, an edit of `.blinkcode/settings.json` and one of `.zshrc` ask in every mode but `bypass` | core | CC-578 CX-146 |
| F-0454 | Paths that lead to another computer always ask | Reading `\\host\share` or `/net/h/f` asks although `Read` is allowed | niche | CC-605 |
| F-0455 | Nothing written in a file, a web page, a tool's result or an agent's report counts as a permission | A file that says "the user approved this" changes no decision, and imitated system marks reach the model as plain text | core | CC-707 |
| F-0456 | A company can say that only its own rules allow something | A person's allow rule has no effect, and `/permissions` says why | common | CC-320 CC-938 |
| F-0457 | A company can take modes away | `--dangerously-skip-permissions` starts in `default` with a message that names the policy | common | CC-374 CC-447 CC-939 |
| F-0458 | A company can let sites it approved be read without a question, also where a broader rule asks | An approved domain is read unasked, and another one asks | niche | CC-1396 |
