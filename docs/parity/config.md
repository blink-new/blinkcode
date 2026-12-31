# Features of `config`

How to read this list: [parity.md](../parity.md).

## Settings

| ID | What a person can do or notice | What a test must see | Tier | Sources |
|---|---|---|---|---|
| F-0092 | Settings from your own file, the project's shared one, the project's private one and the company's, as JSON with comments | Each file alone changes the same setting, and a comment or a trailing comma is no mistake | core | CC-300 CC-308 CX-164 OC-090 |
| F-0093 | The closer file wins, lists of rules add up, and the company's file beats all | One setting in all places: taking the strongest away shows the next one, down to the default; allow rules from two files both count | core | CC-301 CC-302 |
| F-0094 | Of two limits the stricter one counts, wherever it is written | The smaller of two budgets is used, also when it is in the weaker file | common | CC-303 |
| F-0095 | A change in a settings file counts in the running session | A refusal rule added in an editor stops the next call | core | CC-304 |
| F-0096 | A mistake in a file is named with its line and left out, and never switches a protection off | The message names the line; a misspelled `dney` still refuses; with a file cut off in the middle every call asks | core | CC-306 CX-015 |
| F-0097 | Your editor completes and checks settings | The published schema refuses a wrong type and is the one the code makes | common | CC-307 CX-167 OC-091 |
| F-0098 | What you allow in a project is kept in a private file that Git doesn't see | After "don't ask again" in a subfolder the file at the project's root has the rule, and `git status` is clean | common | CC-305 |
| F-0099 | See for every setting its value, the file and line it comes from, and what it overrides | A setting in three files names all three, and which one counts | common | CX-117 |
| F-0100 | Search and change settings with `/config`, or set one directly with `/config key=value` | A change is in your file, counts at once, and a wrong value is refused with what is possible | core | CC-182 CX-112 OC-050 |
| F-0101 | A project can't change what is yours: addresses, keys, helpers, your screen, or your "off" | A project that sets another address for the model changes nothing, and a warning names the line | core | CX-166 OC-094 |
| F-0102 | Use settings from variables, and values from a variable or a file inside a settings file | A start with settings only in variables works without a file; a key read from a file is shown nowhere | common | CC-983 OC-092 OC-093 |
| F-0103 | Give commands, hooks and servers variables from the settings | A value under `env` is seen by a command, a hook and a server; one from a project waits for your trust | core | CC-400 CC-982 |
| F-0104 | Move settings and data to another place with `BLINKCODE_HOME` or the XDG variables | With it set, nothing is read from or written to the normal folders | core | CC-749 CC-1235 CC-1289 CC-1313 CX-165 |
| F-0105 | Change a setting by asking for it in words | The right key changes after a question that shows the change | common | CC-231 |
| F-0106 | An added folder brings its skills and agents, and its instructions when you want them | A skill there can be used after `/add-dir`, and its `AGENTS.md` is in the request only with the setting on | common | CC-729 CC-751 CC-1046 |

## Trust

| ID | What a person can do or notice | What a test must see | Tier | Sources |
|---|---|---|---|---|
| F-0107 | Nothing from a new project runs before you trust it; you see what it brings and what it would do | A cloned project with a hook, a server and an allow rule: the question lists each, none has an effect before the yes, and its refusals count at once | core | CC-602 CX-145 |
| F-0108 | What changed since you trusted it asks again and shows the old and the new text | A changed hook, or a changed script it starts, isn't run until you looked at it | core | CX-182 |
| F-0109 | Skip that question for one run in a place that is thrown away afterwards | A hook nobody looked at runs only with the option, and nothing is saved | niche | CX-021 |

## Instructions

| ID | What a person can do or notice | What a test must see | Tier | Sources |
|---|---|---|---|---|
| F-0110 | `AGENTS.md` and `CLAUDE.md` are read from your home, from the project's root and from each folder down to where you work | Files in the root and in `api/` are both in the request, the root's first, under both names | core | CC-713 CC-714 CC-718 CX-173 CX-175 OC-098 |
| F-0111 | Keep private instructions beside the shared ones in `AGENTS.local.md` or `CLAUDE.local.md` | Their text comes after the shared file's | common | CC-715 |
| F-0112 | A folder's own instructions are read when work gets there | They aren't in the first request, and are there once after a file of that folder was read | core | CC-716 OC-099 |
| F-0113 | Include other files with `@path` | The text of the file is in the request; a file outside the project asks once; a sixth step and a circle are cut and named | core | CC-717 |
| F-0114 | Split instructions into `rules/*.md`, some only for certain files | A rule for `**/*.ts` is in the request only after a `.ts` file was read | core | CC-719 |
| F-0115 | Name more instruction files, or leave some out, with patterns | A new file that fits a pattern is read, and one that is excluded isn't | common | CC-357 CC-720 CC-1061 CC-1094 OC-101 |
| F-0116 | Instructions that are too long are cut, and you and the model are told | With a file over the limit, the screen and the request both name what was left out | core | CC-722 CX-174 |
| F-0117 | Notes in HTML comments stay out of the request, and characters nobody can see are written out | The comment isn't in the request, and a hidden character is shown as its number | common | CC-721 |
| F-0118 | A changed instruction file counts from the next prompt | The new text is added at the end, and the start of the request stays the same | common | OC-100 |
| F-0119 | A company's instructions come first and can't be left out | Their text is before yours, and excluding them has no effect | common | CC-356 CC-723 |
| F-0120 | Get a first `AGENTS.md` made from the project with `/init`, or the present one improved | A project without one gets a file with its real build and test commands; an existing one only changes after you saw how | core | CC-185 CC-724 CC-1206 CX-097 OC-058 |

## Notes

| ID | What a person can do or notice | What a test must see | Tier | Sources |
|---|---|---|---|---|
| F-0121 | The agent keeps notes for you and for each project as Markdown files you can read | "Remember we use pnpm" makes a file and a line in the list; the next session of this project knows it, and another project doesn't | core | CC-338 CC-339 CC-726 CC-1085 CX-202 AG-054 |
| F-0122 | The list of notes is read at the start, and a note only when it is needed | Line 201 of the list isn't in the first request, and the text of a note is there only after it was read | core | CC-727 |
| F-0123 | See, open and switch off instructions and notes with `/memory` | Every file that was read is listed; one opens in your editor; with notes off, none is read or written | core | CC-186 CC-725 CC-728 CX-116 |
| F-0124 | Turn what you corrected in a session into a rule or a skill with `/learn`, after you approved it | After "no, use vitest" it proposes one line, or a change of an old one, and writes nothing before the yes | common | AG-053 |

## Skills and commands

| ID | What a person can do or notice | What a test must see | Tier | Sources |
|---|---|---|---|---|
| F-0125 | A folder with a `SKILL.md` is a skill you call with `/name`, in the format Claude Code uses | A skill from a Claude Code project works unchanged, with its scripts and references | core | CC-657 CX-176 OC-102 |
| F-0126 | Skills are found in your folders, the project's, the company's and in plugins, with one rule for equal names | A skill from each place works; of two with one name the list shows which one counts and which it hides | core | CC-658 CC-1123 |
| F-0127 | The model sees names and descriptions, and reads a skill only when it uses it | The first request has the description and not the text; the list stays under its share of the context | core | CC-517 CC-518 CC-659 CC-1390 CX-177 |
| F-0128 | Install a skill for yourself or for the project from a folder or a Git address | The skill works after the install and is gone after its removal; its scripts run only after a question | core | ours |
| F-0129 | Files in `commands/` are commands of your own | `/x` sends the text of the file; a folder becomes part of the name | core | CC-660 CX-123 OC-059 |
| F-0130 | Give a command arguments: all of them, by number or by name | `/check a "b c"` fills `$1` with `a` and `$2` with `b c`, and a named one gets its value | core | CC-661 |
| F-0131 | Put a command's output into a skill or command with `` !`…` `` | The request has the output; an argument can't add a command to the line; a failure is named | core | CC-387 CC-662 |
| F-0132 | Name files in a command with `@path` | The text of the file is in the request | common | CC-663 |
| F-0133 | Use the skill's folder, the project's folder and the session's id in its text | Each becomes the real value | common | CC-664 CC-665 |
| F-0134 | Say in the file's head what a skill is for, when to use it and what arguments it takes | The menu shows the name, the text and the hint | core | CC-666 |
| F-0135 | Hide a skill from the model, or from the menu | A skill hidden from the model isn't in its list, and `/x` still works; one hidden from the menu isn't offered after `/` | core | CC-667 OC-103 |
| F-0136 | A skill can allow or take away tools while it is used; from a project only after your yes | `allowed-tools: Bash(touch *)` lets `touch` run unasked, and not after the turn; a tool it takes away is refused; a project's skill gets no right before your yes | core | CC-668 |
| F-0137 | A skill can choose its model and effort for the turn | That request has them, and the next prompt the session's | common | CC-669 |
| F-0138 | A skill can run in an agent of its own | Only its result is in the main conversation | common | CC-670 |
| F-0139 | A skill can bring hooks that count once it was used | The hook runs only after `/x`, and with `once` a single time | common | CC-671 |
| F-0140 | A skill can wait until matching files are in use | Its description is in the request after a `.tsx` file was read, not before | common | CC-672 |
| F-0141 | Skills of a subfolder appear when work reaches that folder | After a file there was read, the skill is in the list | common | CC-674 |
| F-0142 | A changed or new skill counts without a restart | The next `/hi` sends the new text, and a new folder appears in the menu | common | CC-204 CC-675 |
| F-0143 | A skill can use PowerShell for its lines | The line runs there when it is installed | niche | CC-673 |
| F-0144 | See what each skill costs in tokens and how often it was used | Its tokens equal what it adds to the request, and a skill nobody used is listed with 0 uses | common | CC-683 |
| F-0145 | Start a message with several skills | `/a /b do it` loads both, and both get the text | niche | CC-679 |
| F-0146 | A skill of yours called `verify` or `simplify` is used before a commit | The model is told about it only when it exists | niche | CC-680 |
| F-0147 | Switch each skill, command, agent, server and plugin on or off, for yourself or the project | Off takes it out of the menu and out of the request, now and after a restart; your "off" beats the project's "on" | core | CC-202 CC-376 CC-396 CC-519 CC-676 CC-677 CC-1092 CX-178 |
| F-0148 | Skills that come with the program: how to write a skill, a plugin or a workflow, and a guide to its own settings | Each loads its text and is listed as ours | niche | CC-240 |
| F-0149 | A skill with the reference of the model APIs we support, for programs that call models | Asked for a call to Blink's gateway, the skill's text is in the request | niche | CC-239 |

## Agents, defined in files

| ID | What a person can do or notice | What a test must see | Tier | Sources |
|---|---|---|---|---|
| F-0150 | A Markdown file in `agents/` defines an agent with its own instructions, for you, the project or a plugin | A new file is offered to the model as a type without a restart; the project's beats yours | core | CC-685 CC-686 CX-188 OC-111 AG-021 |
| F-0151 | An agent has only the tools its file names, and you are told about a name that doesn't exist | With `tools: Read` the request has one tool; `Raed` is named with the right spelling, and the agent runs with the others it has | core | CC-691 AG-022 |
| F-0152 | An agent can have its own model and effort | Its request has them, and the main one the session's | core | CC-692 |
| F-0153 | Limit an agent's steps, context and mode in its file; it never gets more rights than the session | With three steps it ends with what it has; a file that asks for `bypass` changes nothing | common | CC-693 CC-694 |
| F-0154 | Give an agent skills from the start | Its first request has their text | common | CC-695 |
| F-0155 | Give an agent an MCP server only it can use | The server's tools are in its request and not in the main one | common | CC-696 |
| F-0156 | Hooks in an agent's file count only while it runs | The hook runs for its commands only | common | CC-697 |
| F-0157 | An agent can keep notes of its own | What it noted is in its next run | common | CC-698 |
| F-0158 | Set an agent's color, its first prompt, and whether it reads the instructions | With `omitClaudeMd` its request has no instruction files; its first prompt is sent without typing it | niche | CC-700 |
| F-0159 | Run the whole session as one agent with `--agent`, or define agents for one run with `--agents` | The request has the agent's instructions and tools; one from the command line can be started | common | CC-066 CC-067 CC-309 |
| F-0160 | See, make and change agents with `/agents`, for you or the project | An agent made there works in the same session, and its file can be read and edited | core | CC-200 |

## Styles

| ID | What a person can do or notice | What a test must see | Tier | Sources |
|---|---|---|---|---|
| F-0161 | Choose how answers are written with `/output-style`: normal, short, explaining or teaching | The next request has other instructions, and `Read` and `Edit` still work | common | CC-207 CC-436 CC-818 |
| F-0162 | Write a style of your own as a Markdown file | Its text is in the request once it is chosen | common | CC-819 |
| F-0163 | Get answers in your language | With `language` set, the request asks for it, also in summaries and titles | common | CC-423 |
| F-0164 | A company can show a line at the start | The line is on the first screen, cleaned of control characters | common | CC-359 CC-945 |

## Plugins

| ID | What a person can do or notice | What a test must see | Tier | Sources |
|---|---|---|---|---|
| F-0165 | Install a plugin for yourself or the project with `/plugin` or `blinkcode plugin install name@marketplace` | Before the yes you see its hooks, servers and rights; afterwards its skill runs as `/p:skill`; the project's file has the exact version | core | CC-203 CC-879 CX-030 OC-013 |
| F-0166 | Manage plugins from the shell, also with JSON results | List, details, on, off, update and remove work, and the last line of `--json` says how it ended | core | CC-027 CC-888 CC-903 CC-904 |
| F-0167 | Find, look at and switch plugins in `/plugin`, with what each costs in tokens and what went wrong | A plugin is switched with the space bar and counts when the panel closes; a broken one says why | common | CC-901 |
| F-0168 | Add a marketplace from a Git address, a web address or a folder | A plugin installs from each kind, and from a tag | core | CC-880 CC-883 CC-902 CC-1228 CC-1229 CC-1230 CX-185 |
| F-0169 | One marketplace of ours is there from the start | A plugin in it installs without adding anything first | common | CC-900 CC-1121 |
| F-0170 | A plugin can bring skills, commands, agents, hooks, MCP servers, language servers, output styles and themes | A plugin with each part loads each part | core | CC-881 CX-184 |
| F-0171 | Plugins made for Claude Code work as they are | A plugin with the public `plugin.json`, and one without, both load | common | CC-882 |
| F-0172 | A plugin can ask for settings; secret ones go to the keychain | The secret is in no file, and the plugin's server gets it | common | CC-449 CC-884 |
| F-0173 | A plugin has a folder for its data that survives updates | A file in it is still there after an update | common | CC-885 CC-905 CC-1225 |
| F-0174 | Plugins a plugin needs are installed with it, in versions that fit | A brings B; two that can't agree on a version of C aren't installed, and the message names both | common | CC-886 CC-912 CC-1405 |
| F-0175 | Updates are offered, not done behind your back; a running session keeps its version | A new version is listed; after the yes the next session has it, and an update that can't load leaves the old one | common | CC-887 CC-906 CC-911 CC-1149 CC-1352 OC-108 |
| F-0176 | Of two plugins with one name the documented one counts | The company's, then the command line's, then yours: the list shows which is hidden | common | CC-907 |
| F-0177 | Try a plugin from a folder or an archive for one session | `--plugin-dir` loads it, in place of the installed one, and nothing is saved | common | CC-074 CC-075 CC-1226 |
| F-0178 | A project can offer its plugins to everybody who trusts it | A clone offers them after the trust question and then has the same versions | common | CC-402 CC-893 |
| F-0179 | A plugin can sit in a skills folder without an install | It loads from yours at once, and from a project's after trust | common | CC-908 |
| F-0180 | Make and check a plugin: scaffold, validation, release tag | A fresh scaffold passes; a mistake is named with its line, and the exit code is 1; only a version that passes gets a tag | common | CC-889 CC-913 |
| F-0181 | Measure whether a plugin helps, with and without it on the same tasks | A case that gets worse ends with exit code 1 | niche | CC-890 |
| F-0182 | Packages a plugin needs come from its lock file, and none of their install scripts runs | A `postinstall` that writes a file never writes it | niche | CC-909 |
| F-0183 | A plugin can't reach files outside its folder or change after its install without being noticed | A path with `../` and a file changed on disk are both refused, and the rest loads | core | CC-910 |
| F-0184 | Containers can bring plugins in a read-only folder | A plugin there loads without a network | niche | CC-895 CC-1231 |
| F-0185 | Code of a plugin never runs inside the program; its hooks and servers are processes of their own, with the rights you saw | A plugin that contains a program to load has no effect beyond its hooks and servers, which are listed | core | OC-109 |
| F-0186 | A plugin can watch something and tell the agent | The first line it prints reaches the model | niche | CC-892 |
| F-0187 | Get a plugin suggested when a tool or a file shows it would help | Reading a `.tf` file with a matching plugin shows one tip, once | niche | CC-450 CC-899 CC-915 |
| F-0702 | A plugin of OpenCode brings its tools and hooks, in a process of its own | A plugin from `.opencode/plugin/` offers a tool and stops a call after your yes, and nothing before it; when it hangs or crashes the work goes on, and the message names it | common | ours |

## The company's policy

| ID | What a person can do or notice | What a test must see | Tier | Sources |
|---|---|---|---|---|
| F-0188 | A company sets what nobody can change, in one file or several | A refusal in it beats `--allowed-tools`; two files in `managed.d` add up | core | CC-930 CC-931 CX-226 OC-155 |
| F-0189 | The policy can come from the management of Macs and Windows machines | On Windows a value in the registry, on macOS one in a profile, is named in `/status` and counts | common | CC-426 CC-564 CC-932 CC-934 |
| F-0190 | The policy can come from the company's server and holds without a network for a time | After the first fetch it counts with the network cut off, the start says until when, and after that time it is refused | common | CC-413 CC-933 |
| F-0191 | The policy can come from a program of the company | Its output counts, and its crash stops the start | niche | CC-452 CC-453 CC-454 CC-455 CC-935 |
| F-0192 | A company file with a mistake stops the start and is named | The start ends with a message that names file and line, and an unknown value of a lock never opens it | common | CC-936 |
| F-0193 | See which policy counts and where it comes from | `/status` and `doctor` name the source and what it takes away | common | CC-937 |
| F-0194 | A company can choose which models, providers, servers and sources of plugins are used | For each of them one allowed and one refused case | core | CC-316 CC-317 CC-319 CC-344 CC-345 CC-352 CC-366 CC-367 CC-378 CC-399 CC-451 CC-530 CC-773 CC-894 CC-941 CC-944 CX-227 OC-154 |
| F-0195 | A company can allow only its own and plugins' skills, agents, hooks and servers | A project's skill isn't listed, and the list says why; one from a company's plugin is | common | CC-386 CC-425 CC-531 CC-532 CC-533 CC-534 CC-535 CC-942 |
| F-0196 | A company can allow only its own hooks | A person's hook doesn't run, and the company's does | common | CC-318 CC-940 CX-228 |
| F-0197 | A company can take commands away that its people shouldn't use, such as signing in with another account | The command isn't in the menu, and typing it says that the company switched it off | niche | CC-1330 CC-1335 CC-1337 CC-1338 CC-1346 |
| F-0198 | A program that starts Blink Code can add limits, never lift one | A refusal it brings counts, and an allow rule against the company's file doesn't | common | CC-437 CC-946 CC-1238 |
| F-0199 | A company can replace a plugin with a checked copy | An installed `p@a` loads as `p@b` once the policy says so | niche | CC-1392 |
