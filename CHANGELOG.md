# Changelog

All notable changes of Blink Code, for the people who use it. The form is that of [Keep a Changelog](https://keepachangelog.com/en/1.1.0/). A version is published when it reaches `main`, and only with a section of its own here. What comes next is in [changes](https://github.com/blink-new/blinkcode/tree/main/changes).

## [Unreleased]

## [0.1.10] - 2027-01-02

**A calmer screen, a side question with `/btw`, and every model in one list. Please update: your rules hold in more places.**

- **`blinkcode` always starts a new chat.** `/resume` and `blinkcode --resume` bring an earlier one back.
- **`/btw` asks something beside the work, `/tasks` shows what runs in the background, and `/model` is one list** with your favorites at the top.
- **The first prompt on a Mac with an MCP server no longer stands still.** And when the model names a path on another computer, Blink Code looks there only after your yes.

### Security

- When the model names a path on another computer, such as `\\server\share\x` on Windows or `/net/server/x` on macOS and Linux, Blink Code looks there only after your yes. No rule, hook or model answers that question for you, and full access doesn't ask. Your project, your home folder and folders that you added work as before, wherever they are.
- In a command such a path counts wherever it stands: in a variable, in code, or behind a letter as in `tar -xf/net/…`. Without a sandbox a link to another computer in a project that you don't trust is a question too, once in a session.
- Instructions, skills and settings that are links to another computer wait until you trust the folder. One line names each.
- A command in the sandbox can't look at other computers below `/net` and `/afs`, also when a script names them. What you opened there stays open, such as your project or your home folder, and so does what a command names after your yes.
- `blinkcode import` names what a project links to another computer, and reads it only once you trust the folder.
- Your yes to a command that copies files into a folder, such as `cp a.txt ~/`, opens the copies and nothing else in that folder.
- A folder that you added also stays the one that you added when it is a link in a folder that a session in your home folder has made.
- An address in an answer is checked before it becomes a link in your terminal.

### Added

- `blinkcode sessions list --from claude-code` lists the conversations of Claude Code in this folder, also from `codex` and `opencode`. `blinkcode --resume` opens one by its id or its title, and nothing is sent until you write something.
- `/btw why is this file here?` asks something beside the work. The answer comes on a page of its own while the work goes on, and neither the question nor the answer goes into the conversation. `/btw` alone shows the last one again.
- `/tasks` and ctrl+t also list the commands that run in the background, such as a server the agent has started: for how long, and what each printed last. Its newest lines stand below the list, Enter shows more of them, and ctrl+x stops it. When one ends by itself the last row says so, and its row in the list says how until you have seen it. The last row says how many there are.
- ctrl+f in `/model` marks a favorite, and it stands at the top in all your folders.
- When you come back to the window after five minutes or more, the last row says what ended meanwhile, if it was more than one thing: "While you were away: cargo test failed, 3 prompts answered".
- `/debug` writes what the program does from now on into a log file, and says into which. It holds no prompt, no file and no key.
- `:smile:` and a hundred other names become the picture when you type the second colon.
- `ctrl+x ctrl+e` opens your editor, as in a shell, and `ctrl+n` goes down in the prompt and in its history.
- `/copy 2` copies the answer before the last one, `/copy 3` the one before that.
- When no session of this folder fits, `/resume` says how many there are in other folders.
- Each download has `THIRD-PARTY-LICENSES.txt`: everything that is built into the program, with its licence and the names of its authors.

### Changed

- `blinkcode` always starts a new chat. It no longer asks whether to go on where Claude Code, Codex or OpenCode stopped.
- `/model` has every model in one list: your favorites, those used lately, the recommended ones, and then every maker with its models, the newest first. ← and → go from maker to maker. Older models of a maker are folded, and typing finds those too. Names that move, such as `~openai/gpt-latest`, are no longer in it, and still work when you type them.
- A faster way to a model is no row of its own. ctrl+s puts it in the place of the usual one and says what it costs.
- The large BLINK CODE stays when the first message goes out. It is the first thing of the conversation now, with the folder, the branch and the version below it, and scrolls away with it. The row with the small "B" above the conversation is gone, and its four rows belong to what is said. In a window of 80 columns the large name has room as well.
- What the session has changed and how it is called stand in the row of the folder. The name of the session is also in the title of the window.
- While a turn is longer than the window, what you asked stands in the first row.
- A question about a command always says in which folder it would run.
- At a question of the agent, Esc stops the work, and the next thing you write is a prompt as always. It was a "no", and the model went on and asked what you wanted instead. "No" is still there for that. A plan works the same way.
- `ctrl+t` shows the agents, then the steps of the work, then neither. Without agents it goes to the steps at once.
- `/usage` has numbers at once: those the account said last, with their age, until the new ones are there. It is asked in the background at the start and after your turns, and `r` asks again.
- `blinkcode usage` no longer waits for the name of your workspace, which took several seconds.
- `/usage` says whether your credits are those of this week or this month, when the account says it, and what the last 7 days cost in one number. `d` shows what that is made of.
- Under 1% used says so. It said "1%".
- Extra credits stand on `/usage` without a key. Where your plan pays, every amount on the page is in credits.
- `blinkcode sessions list` and `blinkcode agents --all` say when there are more than they show, and in JSON with `more`. `agents --all` has `--limit`, too.
- `blinkcode sessions list <words>` leaves out archived sessions, as the list without words does, and says how many of them fit. `--archived` searches those.
- A command that changes your home folder itself, or a folder such as `~/.config`, in another way asks to run outside the sandbox: `mv a.txt ~/` or `cp -r site ~/`. Scripts and programs in the same line don't go along; the agent runs them by themselves.
- From 100 columns on, the last row says "thinking low" and "5% of context used". Before the first answer it says nothing about the context.
- "Paid from your plan credits" stands in the last row until your next key, and no longer in the conversation.
- A short answer no longer has "12ms" below it. From one second on a turn says how long it took.
- On the page of `/btw` a long question takes at most three rows, so the answer is in sight.
- When Blink Code asks you something for a server, such as whether it may be used here, the question says "Waiting for you", and the clock of the call above stands still until you answer.

### Fixed

- Choosing another session while an answer runs now opens it. Enter stops the work here, as Esc does, and the keys below the list say so. `/new` and `/resume` with a name do the same. Before, the list closed and nothing happened.
- `blinkcode -p` prints an answer into a terminal as text only.
- Esc that closes the list behind `/` or `@` no longer counts as the first of the two that empty the prompt.
- Pressing Esc several times to stop the work no longer leads on to the earlier prompts, and keeps what you were writing.
- When you stop the work while the agent asks you something, its question goes as well. It stayed there and could still be answered, which did nothing.
- `/status` names the account of the provider that answers now, also after `/model` has changed it.
- The hints under the prompt name the keys you have chosen, and none that you have taken away.
- In the viewer of `ctrl+o`, `?` shows the keys and `ctrl+c` closes it.
- `/diff` no longer says that no file has changed before it has looked.
- `/app` says that there is no desktop app. It opened the permissions.
- `blinkcode sessions list <words>` with `--archived` or `--deleted` searches only there.
- `--limit 0` is refused. It showed 50.
- `blinkcode agents show --json` prints JSON.
- `/undo` and `/diff` no longer take a commit from just before the session, in the same second, for one that was made since.
- On a Mac with an MCP server, the first prompt could stand still for ever. A server that started at the same moment as Git held its output open. Now no program gets files or connections of another one.
- When a command for a key, for headers or for the line under the prompt leaves something running, Blink Code no longer waits for that to end.
- After you stop a prompt that hasn't reached the model yet, the next one goes out, whatever held up the first.
- Some answers with a link in them ended the program. They are shown now.
- After a crash on Windows, `blinkcode --continue` could go on with the session before the last one, without a word. Now it goes on with the last one, also when the program ended right after your first prompt. `/resume` and `blinkcode sessions list` show it at once, too.
- `/resume` no longer says "No earlier sessions" when it couldn't look, as when another program has the files for a moment. It tries again for two seconds, and then says that your sessions can't be read right now. `--continue` says so too, and neither begins a new session nor goes on with an earlier one in its place.
- `/resume` no longer says "No earlier sessions in this folder" when there are some. It could happen while the program was just starting. When two programs began in a new folder at the same moment, one of them could also keep its sessions in a place that no list of that folder showed.
- The sessions of a folder that was moved are listed also when the disk takes nothing new.
- A session whose file can't be read for a moment, as when another program on Windows has it open for itself, no longer disappears from the lists. It is tried again at once, then named as one that can't be read, and is back with the next list.
- A folder whose sessions can't be looked up for a moment no longer passes for a new project.
- A session that had just been opened could be missing in `blinkcode agents` and in the list of open sessions for as long as it was open, when somebody looked at the list in the moment it began.
- A prompt that you send right after `/fork`, `/clear` or `/resume`, before the next session is there, is no longer lost. It goes along, and Enter sends it there.
- What you write right behind `/resume name`, `/model name` or a file after `@` and Enter, while its list is still being looked up, is no longer taken for a part of the name. The Enter counts, and the words stand in the next prompt. Esc takes both back.
- The keys you saved for other providers are read from your keychain once. One start asked for the same key two to five times, and for every provider without one too. A key is read only when its provider is asked for something.
- A key that you save in another window counts from the next prompt on. An open session went on with the refused one until you started again.
- At an empty prompt Blink Code does nothing. When the list of models couldn't be fetched, it asked every provider and every model server on your computer again, five times in the first minute, and it looked every two seconds for a server that wasn't running. Now it asks at the start and when you open `/model`, and looks for such a server when you come back to the terminal.
- A card that came in the first second, such as “Blink can't be reached”, kept the screen busy for as long as it was open. It sleeps now.
- A session that started without a network fetches the list of models after the first answer.
- `blinkcode -p` could say "Interrupted" and end with exit code 130 though its work was done: when a command in the background ended by itself in the very moment in which the run did.
- On a computer without Bash, such as a slim container, the model knows now that its commands run in `sh`. Before, it wrote them for Bash, and you were asked about each one that `sh` reads in another way.
- With `claudeFiles` off, Blink Code no longer opens Claude Code's list of MCP servers, and `--resume` with a title doesn't look through Claude Code's conversations.
- A long paste behind a command such as `/goal` or `/compact` goes out with its words. Only its placeholder did.
- When Blink Code breaks, the message about it can be read, and the shell is left clean. On a Mac a last frame could be drawn over both.
- The large BLINK CODE stays, in gray, while a question stands below the conversation. It left an empty hole.
- Two Esc take away a command that you have begun, one its list and one what you typed. It took a third, and the next command was written right behind it and went to the model.
- A click into the line you are writing, while the list of commands or files is open, and then Enter no longer ends the program. The list closes, as with the arrow keys.
- A turn that failed says once how long it took, and not twice.
- The row that says how a command in the background ended stays there until you press a key, also when a prompt that waited goes out at that moment.
- Ctrl+o on a command shows its whole script, and not only the first line, such as `python - <<'PY'`.
- Long lines that your own `!` command prints go on in the next rows and aren't cut.
- ↑ brings an earlier prompt back with its long paste folded, so the next ↑ goes on to the prompt before it. `/quit` no longer stands in the history.
- An edit that didn't fit at first and did at the second try is no longer red. It says "tried again".
- A long paste that you open with ctrl+o says how many lines are above and below, and ctrl+o folds it again.
- After a command with `!` beside a question, the question has its keys again.
- Of several messages sent while a question waits, the row below it says how many there are, and shows the last one.
- Small windows always name the key that goes from your words to the question. Pages show their keys whenever there is room for them.
- A call that the model sent in a wrong form and sends again is one quiet row, such as "Ask   asking again", and no longer a red "failed" for each try. Ctrl+o has what was wrong with it.
- `/compact` shows that it is summarising, for how long, and that Esc stops it.
- In narrow windows the keys of a page such as `/mcp` keep what Enter does and how to leave.
- In a small window a question always says how to go on. The row of keys went first; now reasons are shortened before it, except what makes a command risky.
- A level that was named and is not sent is always said, also when the list of models comes while the first answer is on its way. The note tells whether the list is not there yet or the model has no levels.
- With `--inline`, a terminal that is slow to say where its cursor is, on a busy computer or over a slow line, no longer gets a window full of empty rows above the conversation. The first frame doesn't wait for that answer any more.
- With `--inline`, the prompt and the rows around it no longer blink while an answer is written, in terminals that can't show whole frames, such as tmux 3.4.
- In `/model` the last row of the list could be below the window while it was the chosen one, at some heights of the window.
- The packages on npm have `NOTICE` now, which names the code from OpenAI Codex. Only the archives on GitHub had it.
- Backspace and Delete take the whole prompt that `/undo` and `/rewind` bring back, as with any marked text. A prompt of several rows says "type to replace" too.
- The start page names who is paid for the model you chose. It went on showing your Blink plan after you had changed to a model of another provider.
- A command that goes on in the background shows what it has printed and "in the background". It also showed the words that tell the model how to go on.
- `--worktree` says in a whole sentence which files aren't committed and so stay where you started.

## [0.1.9] - 2027-01-02

**Please update: your rules hold in more places.**

- **Your rules count for more commands** that reach the same file, command or host in another way.
- **A folder you added stays the one you added,** also when a project later points its name somewhere else.
- **Your company's spending limits hold:** the calls for a prompt and the money for a session.

### Security

- Your `deny` and `ask` rules hold for more commands that reach the same file, command or host in another way.
- **A folder that you added stays the one that you added.** When a folder in `additionalDirectories`, `sandbox.writable`, `sandbox.readable` or `--add-dir` is a link in a project, or becomes one, and leads somewhere else than when you first used it, it stays closed, and one line says where it led before and where it leads now. To open the new place, name it itself. A link that no command can change is followed as before.
- When a name from your settings for all projects, such as `"writable": ["build"]`, is a link in a project and leads out of it, it stays closed until you name the place itself, or name it for this project, as with `--add-dir build`.
- `config/prod.env`, `staging.env` and other files that end in `.env` count as files with keys, as `.env` and `.env.prod` do: reading one is a question, and `/review` and `/diff` name it without its text. `example.env` and the like don't.
- A command for `sh` is read as every `sh` reads it. What only Bash and Zsh have, such as `[[ … ]]` or `{a,b}`, is a question there.
- One more command of the shell is a question when something that it gets could run.
- Git that another command starts is a question when nobody knows in which repository it runs.
- The company's `policy.spending.turnSteps` holds. It counts the calls of the main agent for a prompt. Those of its agents, of reviews and of summaries don't count yet.
- Under the company's `policy.spending.sessionUsd` only the company's own prices count, as under its limits for a day and a month.
- What a part of a line does in the background, such as changing the folder, doesn't count for the commands behind it.

### Changed

- `/doctor` says how far your `deny` rules for files reach when no sandbox holds commands, as on Windows: they hold for the agent's own tools and for what a command names. A program or a script can still open such a file by itself.

### Fixed

- `/undo` no longer takes back what you saved right after a command on a network disk whose clock is ahead. Now it stays, and `/undo` names it as maybe yours.

## [0.1.8] - 2027-01-01

**Please update: this version looks after your own work better.**

- **`/undo` leaves what you saved yourself.** Before, it could take back what you saved while a command was starting, or right after it had ended.
- **`/undo` also brings back what a command locked away.** Before, a closed folder stopped it, and nothing came back.
- **The download is smaller,** 16.7 MB in place of 19.7 on Linux with an Intel processor, and a very long session takes less memory while it opens.

### Added

- `--debug` also writes down why the keychain of Windows or Linux failed: the kind of the error and, on Linux, the name of the answer of the bus. Never its text, which could hold a key. `--debug=keychain` writes only that.

### Changed

- The program for Linux on Intel is 16.7 MB to download, and was 19.7.
- A very long session takes less memory while it opens.

### Fixed

- `/undo` no longer takes back what you saved while a command was starting, or right after it had ended. In a large project that counted as the command's work. Now it stays, and `/undo` names it as maybe yours.
- `/undo` also brings back what a command put into a folder that it then closed (`chmod 000`). Before, it stopped with "Permission denied" and brought back nothing.

## [0.1.7] - 2027-01-01

**Please update: this version gets out of your way in full access, and holds your rules in more places.**

- **`git push` gets out in full access,** also at the end of a line such as `npm test && git push`.
- **`--plain` takes what you type from the keyboard only.** For words from a pipe use `blinkcode -p`.
- **A model you pick while an answer ends counts at once.** Before, the screen showed the old one until your next prompt.

### Security

- Full access asks before more removals that take your whole home folder or project.
- Your rules count for a command that `fd` starts, as they do for `find`, and for what other commands start.

### Changed

- When a command fails because of the sandbox, the model reads that, and how the same command runs outside. Before, a script with a `git push` in it only said "unable to create temporary object directory" or "Couldn't connect to server", and the model looked for the mistake in the wrong place. On Linux the system itself says whether a command wanted to reach another computer, so a log that only speaks of it isn't taken for one.
- **If you use hooks on Windows:** they and the status line now run in the Bash of Git for Windows, as in Claude Code, and in PowerShell where Git isn't installed. Before, they ran in `cmd`, where a script such as `"$CLAUDE_PROJECT_DIR"/.claude/hooks/guard.sh` failed. A line for `cmd` needs a small change: write `$HOME` for `%USERPROFILE%`, and paths with `/` or in quotes, or hand it to `cmd` with `cmd //c "…"`. Git's Bash can't start a `.cmd` file when its path and something you hand to it both have a space, so give it a path without one.
- On Windows without Git, a hook before a call that fails in PowerShell refuses the call, as in Claude Code, because it is probably a guard written for Bash. `"onFailure": "continue"` lets it go on, and `"shell": "powershell"` says that a hook is meant for PowerShell.

### Fixed

- In full access `npm test && git push` reaches the server. Before, the push stayed in the sandbox and failed when something beside it ran code or changed a file. Now the whole line leaves as soon as one command in it has to. Your refusals and those of your company hold as before, and `rm -rf ~/photos; git push` still removes nothing there.
- `--plain` takes what you type from the keyboard only. For words from a pipe use `blinkcode -p`.
- A start is as fast as it was before 0.1.6.
- Commits that are there stay as they are, also when you ask for a push. The line "Made with Blink Code" goes only into commits and pull requests that Blink Code writes itself.
- A model or an effort that you choose while the last words of an answer arrive counts at once when the answer ends. Before, the screen showed the old one until your next prompt.
- `/effort` and "default" count also when you choose them before the session has started, as on a slow computer. Before, nothing was changed and nothing was said.
- A key typed on the first page never ends up in the prompt.
- Characters that can't be seen are spelled out in questions and changes. Where a change turns the line ends of a file from CRLF into LF, or back, it says so.
- On Windows `blinkcode -p` ends at once after its answer. Before, it sometimes never did.
- On Windows, `"shell": "bash"` at a hook takes the Bash of Git, never that of WSL, and `"shell": "powershell"` takes PowerShell 7 where it is installed.
- On Windows, `CLAUDE_CODE_GIT_BASH_PATH` names the Bash for the agent's commands, for hooks and for the status line, if yours isn't where Git puts it.
- A hook for PowerShell can name its script with `${CLAUDE_PROJECT_DIR}`, and `/trust` shows that script and asks again when it changes.
- A hook in PowerShell that ends with 2 stops the call, as one in Bash does.

## [0.1.6] - 2027-01-01

**Please update: this version is about protection.** Your rules and the sandbox's settings mean what they do in Claude Code, and hold in more places. Some commands that ran before now ask, or stay in the sandbox: what changes is marked below.

### Security

**Rules**

- A refusal that did nothing, or less than it said, now holds or is named at the start: a path in quotes, with `$HOME`, `../` or `path:`, several paths in one rule, a domain with a port, and the name of an MCP tool in capitals. On Windows a path can begin with its drive, as in `Read(//c/**/.env)`.
- Paths reach as deep as in Claude Code. `Read(secrets/**)` under `deny` or `ask` holds for every folder of that name in the project, for commands too, and also where a linked folder leads. An exception such as `Read(!secrets/public/**)` opens nothing in a folder that is refused as a whole.
- Rules against edits hold for scripts: with `"deny": ["Edit(vendor/**)"]` no program that a command starts changes anything there. They also hold for Git, `find … -delete` and links, without a sandbox too, and `Write` also when a GPT model makes the file with a patch.
- A file that your `Read` rules refuse is a question when a Git command can show it out of the repository. `/review` and `blinkcode review` leave such files out, and name them.
- A rule can name one parameter: `Agent(model:opus)`, `Read(limit:5)`, `Write(content:*KEY*)`. One for a skill or an agent holds under each of its names.
- Rules, hooks and lists of agents hold for tools of MCP servers by the names that Claude Code shows, also with long names and for the servers of plugins. Where two servers can be written the same, a refusal holds for both, and a permission for neither.
- A tool whose server asks for a person is a question for every call, also with full access.
- **Changed: some permissions open less, as in Claude Code.** `*` and `mcp__*` under `allow` allow nothing: write one rule for each server, such as `mcp__github__*`. `Edit(/src/**)` in your own settings file means the folder of that file: for a folder in each project write `Edit(src/**)`. `WebFetch(domain:example.*)` is `example.org` and not `example.evil.com`.
- A rule under `ask` still asks when a `PreToolUse` hook said yes. A `PermissionRequest` hook can answer the question.
- A hook with `if`, such as `"if": "Bash(rm *)"`, also runs for a command that only may fit, in full access too.

**The sandbox**

- **Changed: when you start in your home folder, commands change nothing there without your yes.** The same holds above it and in folders such as `~/.config`. An `allow` rule for a command, such as `Bash(touch:*)`, doesn't answer that question. A project further below works as before. To work in your home folder as in a project, write `"sandbox": {"writable": ["~"]}` in your settings.
- **Changed: an entry in `sandbox.excludedCommands` is exactly that command.** `docker` is `docker` alone, and `docker *` has anything behind it. A line leaves the sandbox only when every command in it is named. `/doctor` names the entries without a star.
- Commands no longer read more places with keys and private things: the history of more shells and database consoles, sign-ins of more tools and agents, more browsers, mail programs, password managers and messengers, and what editors keep for their extensions.
- More variables with keys stay away from commands, such as `PGPASSWORD`, `MYSQL_PWD` and `GH_PAT`. What only sounds like a key gets through now, such as `MAX_TOKENS`.
- **On macOS, Blink Code hides the variables that it was started with. Changed: hooks and the status line no longer get those that look like keys**, unless their command line names them, as in `curl -H "$SLACK_TOKEN"`. For a script, name it in your settings: `"env": {"SLACK_TOKEN": "${SLACK_TOKEN}"}`. A key that your shell exports can still be found in other programs that you started from there, so don't export keys in the start file of your shell. [What the sandbox covers](docs/sandbox.md).
- Stars work in `sandbox.readOnly` and `sandbox.unreadable`, such as `**/*.lock` and `~/keys/*.pem`.
- In a repository without submodules or other worktrees, a command can't make the first one unseen. `git worktree add` has to run outside the sandbox.

**Who decides**

- A project can't open what your settings have closed in the sandbox, trusted or not.
- What your company closes is opened only by your company, and the refusal says so.
- `denyInsteadOfPrompting`, `disableAutoMode` and `disableBypassPermissionsMode` count, in Claude Code's files and in ours. With the first one a call that needs a yes is refused, and nothing waits for an answer.
- A settings file of Claude Code whose `permissions` can't be understood is named at the start.
- **Changed: in a folder you haven't trusted, a hook, your status line or a command that prints a key waits when the project has something of its own under a name it uses.** That holds for `npx tool` and `python3 -c`, and for scripts of yours that call them. Trust the folder with `/trust`, and they run as before. Until then a hook that checks calls or prompts lets none of them through. Servers of plugins start in a folder of their own, unless their entry names the project. The command that prints headers for a server of yours runs beside your settings, and one of a plugin in the plugin. A server that starts in the project may ask once more after this update. On Windows the programs they name are looked for in `PATH` alone, and no more in the project's folder first.

**Full access**

- Full access asks before more removals that take your whole home folder or project, also when `find`, `ls` or `busybox` stands in front. It can still miss one that is hidden in a script or a program, so it doesn't replace a backup. `find . -empty -type d -delete` and `find ~/docs | xargs rm -rf` run without a question, as `rm -rf ~/docs` does.

### Added

- **The sandbox settings of Claude Code count here, all that close something:** `failIfUnavailable`, `allowUnsandboxedCommands`, `autoAllowBashIfSandboxed`, and the files, variables and places under `credentials` and `filesystem`. What works in another way here is said at the start. Our own names for the same are `sandbox.failIfUnavailable`, `sandbox.onlyExcludedLeave` and `sandbox.withoutVariables`.
- **`blockReadsOutsideWorkingDirectories` and `blockWritesOutsideWorkingDirectories` under `permissions`:** no tool reads or changes a file outside the project and the folders you added, in every mode. Tools that are installed in your home folder, such as conda, nvm, pipx and rustup, keep working.
- `Edit(~/notes/**)` under `allow` lets commands write in that folder too.
- `blinkcode doctor` tries out the sandbox, and says what is missing where it can't hold commands.

### Changed

- With full access, a command may write to a place outside the project that it names, such as `echo x > ~/notes.txt`.
- A place such as `./keys` in `~/.claude/settings.json` begins in `~/.claude`, and one in `.claude/settings.json` at the top of the project, as in Claude Code.
- When your settings close a folder around the project, as with `"denyRead": ["~/"]`, the project stays open.
- The name a model has for a server depends only on the name you gave it. A plugin's tools are called as in Claude Code, such as `mcp__plugin_asana_asana__create_task`.

### Fixed

- The agent can ask questions with several answers, and with up to eight choices. A model that makes a mistake in a question gets it right the next time.
- The agent can go on with an earlier agent, or give one a copy of the project, with every model.
- Going on with a long conversation from Codex keeps the answers. When Codex had summarised it in a form that only OpenAI can read, everything but your own prompts was missing.
- A session that was taken over from Claude Code or Codex goes on with your model when you open it again.
- A review of a merge commit shows what it brought to its branch, as one change.
- With a rule that refuses several thousand files, such as `"deny": ["Read(**/*.lock)"]`, commands run again.
- A rule for a tool that Blink Code doesn't have, or a key of Claude Code in our own settings file, no longer makes every call a question. `/doctor` names such rules.
- A folder in `additionalDirectories` that isn't there is passed over and named. Blink Code didn't start.
- On Linux, a yes to a command that makes a new file outside the project works at the first try.
- A place without a beginning in `sandbox.writable`, `sandbox.readable` or `sandbox.network.unixSockets` lies at the top of the project, also when you start in a folder below.
- When `git config` or `git init` fails in the sandbox with "Device or resource busy", the agent hears that it is the sandbox.
- When your company lets no command run outside the sandbox, the refusal says so. After a change of `sandbox` in your settings you hear which part counts from the next session.
- Git works in the sandbox when you give it settings in variables such as `GIT_CONFIG_COUNT`.

## [0.1.5] - 2027-01-01

**Please update: this version closes gaps in the questions about commands.** It also lets an agent work on a branch of its own with `--worktree`, shows and changes permission rules on a page, and has `/status`, `/diff` and `/usage` say what you asked for on one page each.

### Security

- A rule or a yes for one command no longer counts for what stands beside it in the same line. A command that can find keys, logins or what a rule refuses asks for itself, except in full access.
- A `deny` rule with a pipe, such as `Bash(curl * | bash*)`, now refuses what it names.
- `deny` and `ask` rules also fit other spellings of the same command, such as `/bin/rm` for `rm`, options in another order, and `$HOME` for `~`.
- A command asks when its code names a file with keys, except in full access. Code that names a place of keys and logins, such as `~/.ssh`, doesn't run outside the sandbox together with another command.
- In `auto`, a permission to change any file, such as `Edit` or `Edit(~/**)`, no longer counts: a change outside the project is judged there.
- In a session in your home folder, programs on your `PATH`, start-up files and missing places of keys are protected too.
- On Linux, settings in `~/.config` and `~/.local` stay protected when something else stands in the place of these folders.
- The command of `headersHelper` starts only after a look at the files it runs. A new or changed script in the project waits for your approval.

### Added

- `blinkcode --worktree fix` works in a folder and on a branch of its own, and your folder stays as it is. `#12` as the name starts from a pull request. `blinkcode worktree list` and `remove` look after them.
- On `/permissions` you can add a rule with `a`, remove one with `x` and bring it back with `u`. It counts from the agent's next call on.
- `/init` has the agent write an `AGENTS.md` for your project, or shows what it would change in yours.
- `/import` brings over what OpenCode and Codex are set up with, after your yes and without leaving the session.
- `/plan` with words plans those first. `/mention` opens the list of files.
- In the list of `/resume`, `ctrl+a` shows the sessions of all folders.
- `apiKeyHelper` in the settings runs a command that prints your key, for Blink or for another provider. It runs again when the key gets old or is refused.
- What you send while a question waits stands below it until you have answered.
- The screen says what it waits for when nothing comes back for three seconds, and `/status` how long the last answer took.
- `--append-agent-prompt "…"` adds instructions for every agent of a run, and not for the main one.
- A question about a command that can throw work away names the other agents with changes in the same folder.
- The name of a session stands in the first row.

### Changed

**Full access works as in Claude Code.** It asks only for what your own `ask` rules name, when a hook asks, and before a command deletes your home folder, your disk or a whole project. What your `deny` rules name is refused without a question, and places of keys and logins, such as `~/.ssh`, stay closed, as before. The question about deletions can miss one that is hidden in a program, so it doesn't replace a backup.

#### Pages

- The top of the window and `/diff` show one list: the files this session changed and nobody has committed. Press `c` for all changes since the last commit, and `s` to come back.
- `/status` is one page. `/doctor` has its own, with only what doesn't work and what to do about it.
- `/usage` counts in credits when your plan's credits pay. A provider of your own stands beside it in dollars.
- `/model` shows your own models on top, and prices in what pays for them. The conversation says where another model begins to answer.
- The start page says what waits for you, such as `4 servers need a sign-in, 3 don't work · /mcp`.

#### Going back

- After `/undo` and `/rewind` the prompt that comes back is marked. What you type takes its place, and an arrow key goes into it.
- `/undo` says how many ignored files go back, and `ctrl+o` shows the names of all files. Afterwards a line says how many were restored and how many removed.
- "Go back further" says for each prompt what going back to exactly there brings back.
- A turn whose files were taken back says "undone", until `/redo` brings them back.

#### Names and words

- `/` finds skills and commands by what they are for when no name fits. `@` shows files before agents.
- `--permission-mode` takes the names on the screen, such as `ask-first` and `full-access`. The old ones still work.
- `blinkcode import` asks for settings and MCP servers one after the other, and you can name the servers you want.
- After `/login` a line says who pays now.
- `/resume` shows which session is open in another window, and opens it as a copy.
- On Linux, the agent and `/status` are told which empty folders are there only because of the sandbox.
- When Blink Code itself breaks, it says so in one line, with the place of the report and the command that goes on with your session. The report quotes nothing of your conversation or files.

#### Speed

- A session with long thoughts, or with much from other agents, opens up to three times as fast and takes less than half the memory.
- Requests to Blink of up to 8 MB are sent packed, so a long conversation arrives sooner on a slow line.
- An agent that may use only some MCP servers isn't told about the others.

### Fixed

#### Work and sessions

- On a new computer, the first request has the level that `--effort` or the settings name.
- On Linux, a project is found again with its sessions after you rename or move its folder.
- On Linux, the agent no longer asks before it deletes temporary folders of its own commands.
- "✓ Passed" stands only beside a command that ran a check, also for a goal.
- `/diff turn` shows the files as they were before the turn and after it, and leaves out a turn you took back.
- Undo asks about what a command went on changing after Blink Code was closed.
- Esc while it tries to reach the model again gives your message back.
- `blinkcode resume --last` goes on with the last session.
- No agent starts when the folder of the session is gone.
- What was said in an erased session is gone at once, also from the files beside the list of sessions. Each start clears what an earlier version left there.

#### Models, money and sign-in

- A limit in dollars holds when the credits of your plan pay, when a dearer model stands in, and after `/login` to another account.
- With the Vercel AI Gateway, GPT models cost what the gateway says.
- A model name that your provider doesn't list takes a second Enter. A slip no longer becomes the model of all new sessions.
- A model that failed at once no longer stands under "Used lately".
- Without a sign-in, commands that need a session say so and name `/login`. They showed nothing, or waited for ever.
- The sign-in with the browser says that it waits and goes on by itself.
- `/logout` also reaches a Blink model that stands in for another one.
- When macOS keeps your terminal from a computer in your network, the error says where to allow it.

#### MCP servers, skills and hooks

- `/status`, `/doctor`, `/mcp` and `blinkcode doctor` say the same about each server.
- The model hears when a server that failed can be used again.
- `blinkcode mcp add name npx -y server` works without `--`. A timeout below 1,000 counts as seconds.
- A server you remove on `/mcp` is no longer chosen again at once.
- A hook whose script is missing is named from the start.
- A skill that isn't found says "not found", and not "failed".

#### Screen and typing

- After you sent words to a question of an agent, the next sentence never answers another one.
- A change you are asked about stands there whole when it fits into the window. `ctrl+o` shows all of it.
- A failed command shows the line with the error, not only the end of its output.
- The top of the window names the branch you are on, also after it changed.
- A long project path leaves room for the name of the session, and keeps its end in the list of all folders.
- `/review` opens its list when you type it right after the start.
- A rule no longer asks about a command that it can't be about, and a question says each reason once.
- What fits best stands first: `@lib` offers the folder `lib/`, and `/mode ask` chooses "Ask first".
- A pasted name that is no command here is answered at once. A second Enter sends it as a message.
- `/` begins a command in the list of prompts to go back to.
- `--plain --continue` waits for the session before it shows `/usage`, `/status`, `/hooks` or `/permissions`.

## [0.1.4] - 2026-12-31

Work in Zed with `blinkcode acp`, change the provider in the middle of a session with `/model`, and see every open session with `blinkcode agents`. `--continue` also finds a session whose program was killed. While you are writing, no key answers a question. Go to it with ↑ or ↓. Go back to any prompt with `/rewind`; `/redo` asks before it takes away newer work. The screen stays calm while the agent works, and most of a small window belongs to the conversation.

### Security

- A session keeps the permission mode you left it in, also in an editor or opened by a script. Full access returns only when you ask for it.
- Questions about a command that leaves the sandbox always say so.
- `tsc` and `xcodebuild` without arguments count as builds, and no longer as commands that only read.
- A file that a skill or command names with `@` is attached only when reading it needs no question.
- A list of tools in an agent or skill always limits it, also when it can't be read.
- You are told when a skill brings a hook that can answer permission questions, and again when it changes. `/hooks` marks those.
- On Linux, placeholders of the sandbox are made and removed only in the folder that was checked.

### Added

#### Editors, sessions and agents

- `blinkcode acp` runs Blink Code inside Zed, with your settings, rules and sessions. It speaks the Agent Client Protocol, so other editors that do should work too; we haven't tried them yet.
- `blinkcode agents` lists every open session, also in other windows and scripts: what it does and what it waits for.
- `/rewind` goes back to any prompt and says how many prompts the conversation loses.
- `/export` saves the conversation as Markdown or JSON. `blinkcode sessions` lists, exports, imports, renames, archives, deletes and restores sessions.
- Open a session a second time in another window to read it. What you say there goes on in a copy.
- `blinkcode swarm "<job>"` splits a large job between several agents and joins one checked result. It shows a plan with its likely cost and waits for your yes. In our first look at three small jobs, one agent was faster and cheaper, so keep it for large jobs with parts that can be checked separately. Workers use the planner's provider. It can't run on Windows yet.
- `sessions.undoMegabytes` limits the disk space for undo in each project.

#### Models and providers

- `/model openai:gpt-6.3-astra` changes the provider and keeps the conversation. Each key goes only to its own address.
- `planModel` chooses a model for plan mode. `modelPicker` chooses and orders the models in the list.
- `zeroRetention` asks Blink and OpenRouter to use only providers that keep nothing. The gateway itself isn't covered. Companies can set the stricter `policy.zeroDataRetentionOnly`.

#### Plugins, skills and servers

- Plugins made for Claude Code work as they are, including their language servers. What this version can't use is said once, at the install.
- `blinkcode plugin list` names plugins from Claude Code's settings that aren't installed here, with the line that installs them.
- `blinkcode plugin install` takes the version a project asks for and says when a newer one exists.
- `model`, `effort` and `hooks` in the head of a skill count while it is in use.
- `/status`, `/doctor` and `blinkcode doctor` say why an MCP server isn't connected and what to do. Remove your own servers in `/mcp`.

#### Pages and keys

- `/permissions` shows every rule that counts, with its file and line.
- `/review` asks what to review: uncommitted changes, your branch or one commit.
- `/keys reset` brings back the original keys and keeps your old file.
- `/status` shows the proxy and certificates, and what is wrong with them.
- A running loop shows the time of its next round and how to end it.
- The prompt says what Enter and Tab do while the agent works, and that `ctrl+o` shows a long paste.
- `screen.wheelRows` sets how far the mouse wheel moves.

### Changed

- A model from `/model` and a level from `/effort` also count for new sessions. `--model` and `--effort` stay with their session.
- When your chosen model is gone, a new session on the screen uses the default and says why before anything is sent. Without a screen, the start fails and nothing is sent.
- `--resume`, `-c` and `/resume` bring back the model, thinking level, mode and to-do list of a session.
- A session of 0.1.3 or earlier goes on with the provider you use now. On the screen, a line says who answers when it isn't Blink.
- The list of tools stays the same for a whole session, so providers can go on using their cache. With many MCP servers, the model gets short descriptions and looks up the tools it needs. With 80 tools, the first request is about a quarter of its former size.
- DeepSeek V4.1 Flash thinks at low effort unless you choose another.
- Without a network, a turn you wait for ends after half a minute, and your message returns to the prompt. Goals, loops and `-p` go on trying.
- On the page of `/diff`, press `c`, `b` or `t` for changes since the last commit, on the branch or in the last turn.
- `/review` compares a branch with the one it began from.
- `/hooks` shows only what hooks told the model. Look for instruction files in `/context`.
- `/mcp` opens each server on its own page.
- Each permission mode has its own symbol and color. `/status` says what holds commands in the current mode.
- The model's thinking shares one row with the time and the key that stops it.
- `--in-file` is now `--save-in-file` in `blinkcode login` and `blinkcode mcp add`. The old name still works.

### Fixed

#### Work and sessions

- On Linux, Git works when you start in your home folder without a `~/.gitconfig`.
- `/redo` asks before it takes away what is new since you went back.
- `/undo` names a commit that was made since then. It takes the files back, and the commit stays in Git.
- After `/undo`, the agent can create a file again that the undo took away.
- `--continue` and the lists find sessions whose program was killed right after a prompt. Sessions lost this way return by themselves.
- Long prompts, answers and plans come back whole when you resume.
- Opening a very long session takes about a third less memory.
- Slow MCP servers, such as those run with `npx` or `uvx`, can be used in the same session.
- Passed tests count as passed when a pipe hides their exit code. They no longer run a second time for that.
- "3 files changed" counts only the work of the session.
- A goal says why another round follows.
- Scheduled prompts no longer run again in a copy of their session.
- Limits in dollars look up the price at the right provider. After a crash, money that was set aside is free at once.
- A project's start hook runs with your next prompt after you trust it.
- Commands and agents in files such as `reader.md` are found.

#### Screen and typing

- While you are writing, no key answers a question, however long you pause. Go to it with ↑ or ↓, or click. Before, Enter could answer after half a second.
- Enter on a complete command always runs it. A command that you paste on one line is a command.
- In a window of 24 rows, all but six are for the conversation.
- The rows around the prompt keep their place while the agent works, and its status stays long enough to read.
- Up and Ctrl+R bring back everything you typed, including `!` commands. Ctrl+P moves up in a multiline prompt.
- Pasted files and pictures stay in their conversation.
- Esc works in tmux, and counts right after it closes a list.
- In the list of agents, a click opens the agent under the pointer while the answer above it grows.
- One notch of the wheel moves three rows in Ghostty.
- Your shell's cursor color returns when you leave.
- Answers to commands such as `/view` appear in the right order.
- Searching very long lines is about three times as fast.

#### Setup and keys

- A pasted key finds its provider, and Enter never sends it to an unlikely one.
- The start page and `/model` say when Ollama isn't running and how to start it.
- `/model` no longer returns to an older list of models.
- `blinkcode import` keeps models your Blink account has and says what already works here.
- `/usage` shows no dollar amounts where an old session didn't save who paid.

## [0.1.3] - 2026-12-31

Press Esc to stop a task and get your queued messages back. If agents keep running, Blink Code tells you how to stop them. You can keep typing when a question appears without accidentally approving a command. The new layout keeps your request in view and gives you room to compare models (`/model`), add servers (`/mcp`), check costs (`/usage`) and change settings (`/config`).

### Security

- Fixed unintended keyboard approvals.
- Pasted text can't approve plans or answer permission prompts.
- You must see what “Don't ask again” covers before confirming.
- Approval prompts show full paths and require enough room to read the request.
- Commands show every invisible letter, as in `<U+200F>`, and one that holds such a letter always needs your approval.
- Company rules for modes and models apply to all agents throughout the session.
- `companyRulesOnly` restricts automatic approvals to company rules.
- MCP keys now use the system keychain. At startup, keys in your own Blink Code settings move there; settings of other tools stay untouched. Version 0.1.2 can't read keys that have moved.
- `blinkcode uninstall --data` also removes saved MCP sign-ins.
- Pasted `!` commands wait for Enter.
- `/diff` hides the contents of sensitive files such as `.env`. After `@`, they appear only when you type the whole name.
- In pull request and merge queue builds, `blinkcode -p` uses only the base branch for project instructions, settings, skills and hooks. If it's missing, Blink Code skips them.
- If several providers match a key, you choose which receives it.
- Fixed file permission checks and cancellation across parallel agents.

### Added

#### Models, servers and settings

- `/model` shows context size, prices, switching costs and who receives your conversation. Search or pick from recent models and eight recommendations.
- In `/model`, Tab changes how long the model thinks. Left and Right move the cursor. `/effort` lists supported levels.
- `/mcp` lets you review and add servers from Claude Code, Codex, Cursor and other tools.
- `blinkcode mcp import` supports `opencode.jsonc`, sign-in settings and commands that generate headers.
- `/config` saves common settings with Enter. Use `/config key=value` for others.
- `blinkcode import` previews Codex and OpenCode settings. It skips keys, preserves originals and asks before enabling project code or relaxing protections.
- `/skills` lists and searches skills and commands. `/agents` lists available agents.

#### Agents and goals

- Ctrl+T shows up to three agents side by side. Type to filter, press a number to open one or Esc to close.
- Press Ctrl+X twice to stop the selected agent or Alt+X twice to stop them all and keep your session open.
- After a crash, resume agents under current permissions. Reports list changed files, failed edits and the last command's result.
- `@` offers agents beside the files. Each agent's row and Ctrl+T say which agent it is and which model it uses.
- `/goal`, `/loop` and `/schedule` work interactively as well as with `-p`. Press `s` to stop a goal or `x` to remove a scheduled prompt.
- `/goal clear` and `/goal off` stop a goal. `/goal go on` and `/goal resume` continue a paused goal.
- `/undo` reverses a goal in one step and restores its prompt.

#### Sessions and tools

- Copy a session with `/fork`, name it with `/rename` or search it with `/search`.
- `/search` shows how to copy and close. It counts only what you can see, and includes thoughts with `/view verbose`.
- Updates include a one-line summary. Read more in `/changelog`.
- `blinkcode app-server` runs sessions for editors and scripts over standard input and output, one JSON message per line. The client handles approvals.
- `blinkcode mcp serve` shares file and web tools under your rules and hooks. It blocks shell commands and anything requiring approval.
- Gradle and Maven 3.9+ can use cached packages in the sandbox. [Fetch missing packages outside it](docs/sandbox.md).
- `--debug` adds a `times` line per request with connection, upload, first byte and first word timings.

### Changed

#### Permissions and review

- The modes are now Ask first, Accept edits, Plan mode, Auto mode, Allowed only and Full access. Try `/mode accept edits`.
- If you started with Full access, Shift+Tab and `/mode` can switch back to it.
- Approval prompts distinguish new files from edits and show how long approval lasts. You can decline and suggest what to do instead. Plans stay in the conversation whatever you answer. The timer pauses while you decide.
- For a line with several commands, approval prompts name everything that matters, the most serious first. The agent's reason stands above the command in quotes.
- `sandbox.readable` allows reads without asking when you name the exact key file.
- Personal MCP servers start in separate folders without per-project approval. Set `cwd` or use a path like `./server.js` to start in the project. Check with `blinkcode mcp get NAME`.
- `blinkcode mcp list` shows replies as they arrive and waits up to 10 seconds.
- Automatic reviews are off by default. Set `review.when` to enable them. `/review` now starts a review, like `blinkcode review`.

#### Keys and pages

- `?` shows common shortcuts. `/help` lists all. `blinkcode -h` fits one screen. `--help` groups all options.
- The list after `@` starts with recently changed files.
- `/help`, `/status`, `/usage`, `/context`, `/plan`, `/hooks` and `/diff` open on separate pages. Scroll with `j` and `k`. Close with Esc or `q`.
- In the `/` menu, Enter runs commands without arguments. For commands and skills with arguments, Enter completes the name. Press Enter again to send.
- Spaces in command and skill names become dashes.
- Page Up and Page Down scroll lists. Esc restores your draft from the Ctrl+P menu. Ctrl+C does the same in Ctrl+R search.
- Ctrl+O expands long output. Press `/` to search, even while it loads, or Enter on a prompt to see instructions and hook messages.
- In the Ctrl+O page, `l` opens the list of all calls.
- Alt+S toggles steps. Alt+O switches views. `/view verbose` keeps the model's thinking visible between steps.
- Use `/undo` in place of the old `u` shortcut. Click `/diff turn` or `/undo` in the header without losing your draft.
- `/usage` shows remaining plan credits, reset date, session cost and 7 days of usage. Press `d` for tokens.
- Outside `/usage`, costs appear for limits and spending decisions. Set `screen.cost: true` to always show them.
- `/context` shows how much space your files and servers take. Press `d` for details.
- `/status` (or `/doctor`) shows settings, setup issues and how to resume. `/hooks` shows hook activity. Manage project trust with `/trust`.
- The header counts uncommitted files in Git projects. Small changes stay expanded. `/undo` groups ignored files and restores them too.
- Answers wrap at 88 columns unless you change `screen.proseWidth`. Code uses the full width.
- First-time setup accepts clicks. `--plain` prints setup once for screen readers. `--inline` uses your terminal's scrollback.
- Replies start sooner with early connections and compressed requests to Blink.
- Links to your AI balance and keys open `cloud.blink.new`.
- With many skills, requests carry at most 4,000 tokens about them, down from 20,000. The model searches for the rest.
- The model sees both ends of large pastes and can read the rest.

### Removed

- Retired `plansDirectory` and eight unused `screen` settings (`syntaxColors`, `autoScroll`, `tips`, `workingWords`, `turnTime`, `suggestions`, `timeFormat` and `reasoning`). Existing settings files still work.

### Fixed

#### Work and spending

- On macOS and Linux, killing Blink Code stops its commands, except those you explicitly detached.
- Messages reach the main agent while others work. Drafts stay separate. Only the main conversation queues messages.
- Stopping returns messages queued with Tab to the prompt. If you're typing, recover them with Ctrl+S.
- `--max-budget-usd` and `--max-tokens` account for thinking and parallel agents. The run stops if the budget can't cover at least 2,000 tokens for a long answer.
- Goals require fresh checks and stop after three rounds without progress, even before the default 8-hour limit. Missing prices and exhausted budgets have distinct messages.
- Failed checks stay visible until the same tests pass. Edits invalidate earlier results. Skipped checks don't count as passes.
- `/trust` picks up changed hooks and applies trust decisions without restarting.
- Undo skips scans of your entire home folder. Read-only commands start immediately. Other commands wait up to 150 ms for backups, or 10 seconds for destructive commands. `/undo` warns about incomplete coverage.

#### Typing and sessions

- `blinkcode login` checks another provider's key before saving it, then uses that provider's models.
- `blinkcode help`, `blinkcode help <command>` and `blinkcode version` work signed out. A single word such as `blinkcode setup` waits for Enter.
- Ctrl+Y restores consecutive cuts with Ctrl+W, Ctrl+U and Ctrl+K. `Ctrl+_` undoes typing in modern terminals.
- On Linux, Ctrl+V recognizes text copied alongside an image.
- Ctrl+G falls back to nvim, vim, vi or nano if your editor is missing. Ctrl+Z returns cleanly to the shell.
- `blinkcode --resume` without a session opens the list. Resuming works immediately after exit. `--continue` finds sessions with just a goal or scheduled prompt.
- You can send a message just as a task ends. Sent messages stay visible until the agent reads them. `/clear` keeps your model, thinking level and theme. `/clear`, `/resume` and `/fork` keep what you type during the switch. Sessions containing only `!` commands are saved.
- "Again" hints, such as "ctrl+c again leaves", stand exactly as long as the second press counts.
- On the first screen, the answer to a command goes with the next key.
- Pressing Esc twice says so when there is no earlier prompt.
- Blink Code starts even if its own log can't be written.
- `screen.notify`, `screen.terminalTitle`, `screen.respectGitignore`, `screen.screenReader`, `commands.timeoutMs`, `commands.shell` and `gitInstructions` now take effect. `/doctor` flags inactive settings.
- On Windows, `blinkcode update` and `blinkcode uninstall` wait up to 10 seconds for locked files.

## [0.1.2] - 2026-12-31

Every start leads to a model now. With a sign-in that no longer worked, 0.1.0 and 0.1.1 answered each prompt with "Invalid API key" and showed no way on.

### Security

- A command in the background could swap a folder of your project for a link while `/undo` saved or brought back files, and files outside the project could then be read or written. Undo opens each folder without following a link now.
- A repository whose settings lead to another folder shows nothing of that folder to the model before you trust it.

### Added

- The first start offers three ways to a model: sign in with Blink, use your own key, or use a model on this computer. A key that is already in a variable is offered by its name. A pasted key is recognized, checked and kept in the keychain of the system, never in a file.
- `/login` and `/logout` inside a session. The conversation and what you were writing stay.
- When your AI balance is low or a limit of your key is nearly used up, one line says so.
- When Claude Code, Codex or OpenCode stopped halfway in a folder, `blinkcode` offers to go on there. Nothing is sent before your yes.
- `blinkcode dare` lets you destroy a copy of your project and brings it back.
- `sandbox.readable` opens a single place where keys are kept, for reading only, and `sandbox.network.unixSockets` a socket.
- `!` in an empty prompt runs a command of your own. The agent sees the command and its output with your next prompt. Tab completes it, and Ctrl+B lets it go on in the background.
- Several questions of the agent are one form: go back and forth, choose or write, and send all answers together.
- The mouse: click whatever a key can choose, and mark text to copy it as it was written. `screen.mouse: false` leaves the mouse to the terminal.
- What you paste is marked as somebody else's words, so nothing in it can count as your yes.
- `/mcp` shows your servers: what each one runs, its tools and its state. Let one in, switch it off, sign in, or start it again.
- Themes of your own in `~/.config/blinkcode/themes`, and those you have for OpenCode as they are.
- `/statusline` builds the line under the prompt from ready parts, or has the agent write a script for it.
- Attached pictures are drawn in terminals that can, such as kitty and Ghostty.
- The key files of Claude Code and OpenCode work as `keys.json`, copied or as a link.

### Changed

- That plan credits pay is said once, in one line. `blinkcode usage` has the numbers.

### Fixed

- In Ghostty, WezTerm and GNOME Terminal, and in tmux with `focus-events on`, a question before a command took no answer: Enter did nothing, and `1` went into the prompt. The program and the terminal told each other about the focus without end, also while nothing happened.
- A sign-in that no longer works is said at the start, before you type, with the three ways beside it. After a new sign-in, a prompt that got no answer is sent again by itself. This also holds for the Free plan, for used-up money and when Blink can't be reached.
- A key in `BLINK_API_KEY` that no longer works is named, and after your yes it is passed over in this session.
- `blinkcode -p`, `doctor` and `auth status` say whose key was refused, where it is kept and which command helps.
- On Windows, the screen took no keys any more after another session was opened in it.
- With `--plain`, pasted lines are one prompt. Before, each line was one, and a line with `/exit` or `yes` in it had an effect.
- An effort that is chosen right after the first start is shown.
- Enter during a countdown to the next try makes that try at once, also when something was typed and deleted.
- A prompt and a setting are kept also when you leave right after them.
- When the program is ended from outside, it says how to come back to the session.
- `--inline`: over a slow line rows no longer come twice after the window got another size, and after Ctrl+Z the prompt stands below what the shell has printed.

## [0.1.1] - 2026-12-31

`npm install -g blinkcode` is all it takes now. Who has it as `@blinkdotnew/blinkcode` gets the same versions there.

### Security

- A command in the background could swap a file for a link while the agent read or changed it, and the agent then used a file from elsewhere. Only the place that was allowed is opened now. A question about a file behind a link says where it leads.
- Looking at a repository starts no program that its settings name, whatever version of Git you have.
- On a line that hangs, a key could answer a question that was not on your screen yet. Now an answer counts only when your terminal has shown the question.
- `sandbox.readOnly` and `sandbox.unreadable` close these places to every command in the sandbox, also to one that hides the name in a script.

### Added

- The package `blinkcode`.
- A provider of your own can be described in full in the settings, with its models, windows and prices.
- Limits for a day and for a month, over all sessions on this computer. At 80% one line says so.
- A company's rules can come from an address, and are fetched again every hour.

### Changed

- Fewer questions for commands in the sandbox: `uv run`, `go mod tidy` and `npx` with a program of the project, deleting a cache that Git ignores, and what a session made itself in `/tmp`.
- Commands that end with a run are gone when the run is.

### Fixed

- A session goes on when something in it is larger than the window of the model: a message, a picture, a result or an instruction file. Rules such as "never push" stay in it word for word.
- What a stopped command had printed is not lost.
- Two sessions in one project leave no empty folder behind.
- On Windows, a status line whose command has quotes in it works, and a command that was let go can go on printing.
- An installation that npm could not complete yet says so, and how to repair it.

## [0.1.0] - 2026-12-31

The first release, an early preview.

### Added

- Sessions in the terminal and single runs with `blinkcode -p`.
- Models of Blink's gateway, of other providers with your own key, and on your computer.
- A sandbox for commands on macOS and Linux, and `/undo` for everything a turn changed in the project.
- `/diff` for what changed, `/keys` for shortcuts of your own, and `--inline` to stay in the terminal's scrollback.
- Commands on Windows, in the Bash of Git for Windows, after a question for all that do more than read.
- Rules for what may run: `allow`, `ask` and `deny`, written as for Claude Code.
- Agents, goals, `blinkcode review`, skills, hooks, plugins and MCP servers.
- Tokens and dollars on the screen, and limits for both.

### Not there yet

- A sandbox on Windows.
- Changing the provider within a session.
