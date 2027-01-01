# Features of `cli`

How to read this list: [parity.md](../parity.md).

## Starting the program

| ID | What a person can do or notice | What a test must see | Tier | Sources |
|---|---|---|---|---|
| F-0018 | Start a session in this folder by typing `blinkcode`, or in another one with `-C <folder>` | The prompt appears, and a file the agent writes lands in the folder that was named | core | CC-001 CX-008 OC-001 |
| F-0019 | Give the first prompt on the command line: `blinkcode "fix the tests"` | The request holds that text without a key press, with invisible characters taken out | core | CC-002 CX-001 |
| F-0020 | `--version`, `--help`, `help` and `help <command>` answer at once, without network, sign-in or files | Both exit 0 in an empty home folder with the network cut off | core | CC-083 |
| F-0021 | A mistyped command names the one that was meant and starts nothing | `blinkcode udpate` names `update`, exits with the code for wrong usage and sends no request | common | CC-007 |
| F-0022 | Complete commands and options in bash, zsh, fish and PowerShell with `blinkcode completion <shell>` | In a real zsh, `blinkcode upd` and Tab become `blinkcode update`, and each other shell loads its script without an error | common | CX-035 OC-006 |
| F-0023 | Choose the model for one run with `--model`, without changing any settings file | With a different model in the flag, the variable and the settings, the request has the flag's, and the settings file is byte for byte the same | core | CC-033 CX-002 |
| F-0024 | Choose for one run how hard the model thinks, with `--effort` | `--effort low` is in the request, and the settings file is unchanged | core | CC-034 |
| F-0025 | Switch web search, agents and notes on or off for one run | With each of them off, neither its tools nor its text are in the request, and the next run has them again | common | CX-013 CX-055 |
| F-0026 | Add settings for one run with `--settings <file or JSON>`; they beat yours and the project's, never the company's | A model set only in `ci.json` is used with `--settings ci.json`; a company refusal still holds | core | CC-072 CX-010 CX-011 |
| F-0027 | Leave out your own or the project's settings for one run with `--setting-sources` | With `--setting-sources project`, a model from your own file isn't used; with `user`, a hook of the project doesn't run | common | CC-073 CX-054 |
| F-0028 | Start with nothing but the built-in tools for scripts: `--bare` reads no hooks, skills, instructions, notes or MCP servers | In a folder that has a hook, `AGENTS.md` and `.mcp.json`, the request shows none of them and the hook never runs | common | CC-076 CC-1260 CC-1261 |
| F-0029 | Find out what causes a problem by starting with every customisation off: `--safe` keeps the sign-in, the model, the tools and the company's policy | A project's skill and MCP server are gone, `Bash` still works, and a company refusal still counts | common | CC-077 CC-1252 |
| F-0030 | Send text that begins with `/` as it is, with `--disable-slash-commands` | `/anything` reaches the model as plain text and no skill is listed | niche | CC-079 |
| F-0031 | Write down what the program does with `--debug`, for all parts or some, or into a file you name; also from a running session with `/debug` | The file exists afterwards; with `--debug=!mcp` it has no line about MCP; `/debug` starts one in a running session; none ever holds a key | core | CC-081 CC-082 CC-219 CC-961 CC-1074 CC-1075 CC-1325 OC-005 |
| F-0032 | See the exact text the model gets, without sending it | The printed JSON holds the project's `AGENTS.md` text and equals the request sent later, byte for byte | niche | CX-037 |

## Runs without the screen

| ID | What a person can do or notice | What a test must see | Tier | Sources |
|---|---|---|---|---|
| F-0033 | Do one task without the screen and print the answer: `blinkcode -p "…"` | Standard output has only the answer; progress and warnings go to standard error; the exit code is 0 | core | CC-003 CC-1160 CX-041 OC-021 |
| F-0034 | Pipe text into a run, as the prompt or beside it | `echo data` piped into `-p "sum"` puts both in the request; more than the limit ends with a message and no request | core | CC-004 CX-042 |
| F-0035 | Tell from the exit code why a run failed: sign-in, payment, turn limit, budget, refusal, time, interruption | Each cause, made by the scripted server, gives its own documented code | core | CC-101 CC-1273 |
| F-0036 | Pick plain text, one JSON object, or a JSON line for every event with `--output-format` | Each form parses as documented, and a run that ends early still ends with valid JSON | core | CC-042 CX-043 OC-024 AG-068 |
| F-0037 | Read answer, cost, tokens for each model, duration, turns, refused calls and session id from one JSON object | The object has every field, and tokens and dollars equal what the scripted server reported | core | CC-100 CX-047 |
| F-0038 | Tell from the result what ended a run: done, turn limit, budget, an error, or an answer that doesn't fit the schema | Each ending, made on purpose, gives its own word in the result | common | CC-102 |
| F-0039 | The first event says what the session has: model, tools, MCP servers, skills, agents, folder, mode and version | The first line parses and lists a fixture skill, agent and server | core | CC-104 CC-1147 CX-044 |
| F-0040 | Follow every message, tool call and tool result as events that name each other | A command gives a start and an end with one shared id, inside a turn that has a start and an end | core | CC-105 CX-045 OC-025 |
| F-0041 | Tell edits, commands, searches, MCP calls, thinking, to-do lists and agents apart in the events | A run that edits, searches and calls an MCP server has the three kinds, and each validates against the published schema | common | CC-115 CX-046 |
| F-0042 | Get text while it is written, with `--include-partial-messages` | The pieces joined together equal the final text | common | CC-044 CC-106 |
| F-0043 | See each retry as an event with its number, its wait and its cause | One 529 from the server gives one event with attempt 1, the wait and status 529 | common | CC-107 |
| F-0044 | See in the first event which plugin or MCP server could not be loaded, and why | A server with a wrong entry and a plugin that can't load are listed with their errors, and the run goes on | common | CC-108 |
| F-0045 | See every refused call as an event and again in the result | A refused `Bash` call is in both, with the rule that refused it | common | CC-110 |
| F-0046 | See when a conversation is summarised, why, and how large it was | A compaction asked for by the caller gives an event with `manual` and the tokens before it | common | CC-111 |
| F-0047 | Follow background commands and agents through events | One background command and one agent each give started, changed and ended, in that order, with one id | common | CC-103 CC-112 CC-1064 CC-1146 |
| F-0048 | See hooks run, with their exit code, when asked for with `--include-hook-events` | A hook on `PreToolUse` gives a start, and an end with its exit code, only with the option | niche | CC-045 CC-113 |
| F-0049 | Know that a long command is still running, from a sign of life every 30 seconds | A command of 65 s gives two of them | niche | CC-114 |
| F-0050 | Get the text of agents too, each marked with the call that started it | The agent's text is there only with the option | niche | CC-047 CC-1171 |
| F-0051 | Send several prompts into one run as JSON lines, and get them echoed if wanted | Two prompts give two results in one session, and with the option each prompt comes back as an event | common | CC-043 CC-046 |
| F-0052 | Control a run from another program: interrupt, change model or mode, answer a permission question | An interrupt ends the turn; the next prompt goes to the model and runs in the mode that were set in between; a line answers a question | common | CC-116 CC-370 CC-1294 |
| F-0053 | Hold the answer to a JSON Schema with `--output-schema` | The result validates; a schema that is wrong itself ends the run before any request; five answers that don't fit end it with their own code | core | CC-048 CC-124 CC-294 CC-1132 CC-1359 CX-048 OC-027 |
| F-0054 | Write the answer to a file as well with `-o` | The file equals standard output | common | CX-049 |
| F-0055 | Stop a run after a number of model calls with `--max-turns` | A model that never stops is stopped after exactly that many requests | common | CC-049 CC-1196 |
| F-0056 | Stop a run before it costs more than an amount, agents included, with `--max-budget-usd` | The sum of what the server reported never passes the amount, and the result says the budget ended it | common | CC-050 |
| F-0057 | Stop a run after a time with `--max-time` | A run that would take longer ends in time with its own exit code, and its commands are gone | common | ours |
| F-0058 | Add to our instructions, or replace them, from text or a file | With both a file and text, the request ends with the file's text, then the text; with a replacement, none of ours is left | core | CC-051 CC-052 |
| F-0059 | A run without a person never waits: what would need a question is refused, and the model is told | A command nobody allowed is refused, the run finishes, and nothing outside the sandbox changed | core | CC-071 CC-117 CC-446 CX-052 |
| F-0060 | Let another program answer permission questions, through an MCP tool or the control lines | The tool's yes lets the call run, and its no refuses it | niche | CC-070 |
| F-0061 | Trust the project for one automated run with `--trust`, so that its hooks and servers load | A project's MCP server is missing without it and there with it, and nothing is saved | common | CX-053 |
| F-0062 | A run can wait until the project's plugins are installed, and says how that went | The first request has the tool of a plugin that wasn't there before; one that can't be installed is an event with its reason | niche | CC-109 CC-1282 CC-1283 |
| F-0063 | Give a skill or a command with the start: `-p "/review main"`, `blinkcode "/context"` | The request holds the skill's text. On the screen a command does what it does when it is typed; with `-p` it answers in words or says what to do in its place, and nothing is sent | common | CC-120 OC-026 |
| F-0064 | Attach files and images to a run with `-f` and `-i` | Two files and one picture arrive in the first request | core | CX-003 OC-022 |
| F-0065 | At the end a run waits for its agents and background commands, up to a limit, and names what it stopped | With a limit of 1 s, standard error names the command that still ran, and it is gone | common | CC-118 CC-1233 |
| F-0066 | Stopping a run stops its commands and leaves a session that can go on | After SIGTERM during a command the exit code is 143, no child is left, and `--resume` works | common | CC-119 |
| F-0067 | A broken settings file doesn't stop a run unless it could hold a refusal | A comma too many gives a line on standard error, and the run goes on with every call asked about, so refused | common | CC-123 CC-1242 |
| F-0068 | A session goes on when its folder is deleted, and commands say what is wrong | After the folder is deleted between two prompts the second gets an answer, and `Bash` names the missing folder | niche | CC-122 |
| F-0069 | Leave no session file behind with `--no-session-persistence` | No file under the data folder is new afterwards | core | CC-060 CC-1271 CX-050 |
| F-0070 | Give a new session an id of your own | The result has that id, and one that isn't valid is refused before any request | niche | CC-058 |
| F-0071 | Keep the sessions of scripts out of the picker | A run isn't in the list, and still opens by its id | niche | OC-023 |
| F-0072 | Run in CI with nothing but a key in a variable | With only `BLINK_API_KEY` set the run succeeds, and no sign-in file is written | core | CX-057 OC-028 |
| F-0073 | Several machines share the cached start of a prompt, because what differs between them comes after it | The system prompt from two different folders is byte for byte the same | niche | CC-055 |

## Commands of the program

| ID | What a person can do or notice | What a test must see | Tier | Sources |
|---|---|---|---|---|
| F-0074 | Check the installation, sign-in, network, settings and helpers with `blinkcode doctor`, which changes nothing | A broken proxy and a wrong permission rule are both named with their place; `--json` parses and holds no key; no file is different afterwards | core | CC-014 CC-218 CC-1334 CX-033 OC-019 |
| F-0075 | List the models you can use with `blinkcode models` | The list has only models with a sign-in or key, each with its window and price | core | OC-011 |
| F-0076 | List, export, import, archive and delete sessions from the shell | An exported session has the same messages after import on another machine; an archived one is out of the list and a deleted one is gone; `list --json` parses | core | CX-024 OC-008 AG-038 |
| F-0077 | See what was spent in a period, by day, project, model and tool, also as JSON | In each of these groupings the totals of 7 days equal the sum of the usage in the session files, and `--json` parses | common | OC-014 |
| F-0078 | Review changes from the shell: uncommitted ones, a branch against its base, a commit or a pull request | Each of the four names a planted bug with its file and line, changes no file, and has its own exit code for findings | core | CX-204 |
| F-0079 | Remove the program with a list of what goes and what stays | The dry run changes nothing; afterwards no program file is left, and sessions and settings are | common | CC-962 OC-020 |
| F-0080 | Delete everything saved about one project, after seeing the list | `--dry-run` deletes nothing; with a yes, its sessions, changes, notes and logs are gone, and other projects' are untouched | common | CC-016 |
| F-0081 | Report a problem from the program: you see all that would be sent, and can save it to a file | Nothing leaves the computer before the yes; the saved file has no key and no path of the home folder | common | CC-234 CC-236 CC-1155 CC-1333 CX-120 |
| F-0082 | Read what changed in each version with `/changelog` | The version that runs is shown first, without network | common | CC-233 |
| F-0083 | Work with the set-up of Claude Code, Codex, Gemini CLI or Cursor without converting it, and bring over what we can't read in place | A Claude Code project's skill, command, agent and MCP server work at once; servers of the others are there after an import; doing it twice makes no doubles, and a dry run writes nothing | core | CC-015 CC-232 CX-115 AG-067 |

## Other programs as the front end

| ID | What a person can do or notice | What a test must see | Tier | Sources |
|---|---|---|---|---|
| F-0084 | Drive sessions from another program with JSON messages over standard input and output: `blinkcode app-server` | A script starts a session, follows a turn, answers a permission question and reads the changed file | core | CX-206 OC-130 |
| F-0085 | Get types for these messages, made from the code | The published schema validates every message of a recorded session | common | CX-207 |
| F-0086 | Use the engine from TypeScript and Python in a few lines | Ten lines in each language run a turn, answer a question with a callback, and go on with the session | common | CC-981 CX-209 OC-132 |
| F-0087 | Work in Zed and other editors that speak the Agent Client Protocol: `blinkcode acp` | A client opens a session, sends a picture, sees an edit as a diff, answers a permission question and forks the session | core | CX-211 OC-133 AG-069 |
| F-0088 | See the open file, the selection and the errors of your editor in the session, connect with `/ide` | With a scripted editor, the open file, the selected lines and its errors are in the next request, and only while they are there | common | CC-088 CC-222 CC-335 CC-337 CC-371 CC-967 CC-1058 CC-1183 CC-1184 CC-1185 CX-114 OC-134 |
| F-0089 | Use sessions, diffs and approvals inside VS Code and its relatives | In a test instance of the editor, a prompt gives an answer and a diff that can be accepted | common | CC-968 CX-210 OC-135 |
| F-0090 | Open diffs in a JetBrains editor and send it the selection | In a test instance the diff opens beside the code, and the selected lines are in the next request | common | CC-969 |
| F-0091 | Open a session with a prompt filled in, not sent, from a link | The link shows the prompt with a warning where it came from, and sends nothing before Enter | common | CC-379 CC-970 CC-971 |
