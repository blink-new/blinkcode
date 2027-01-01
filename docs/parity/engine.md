# Features of `engine`

How to read this list: [parity.md](../parity.md).

## A turn

| ID | What a person can do or notice | What a test must see | Tier | Sources |
|---|---|---|---|---|
| F-0200 | Type while the agent works: the message is read before the next model call | Text sent during a command is in the next request of the same turn | core | CC-140 CX-059 |
| F-0201 | Queue a prompt for after the turn, change it, or take it back | It runs when the turn ends, as you last changed it; one that was taken back never runs | core | CX-025 CX-060 CX-061 OC-029 OC-030 AG-070 |
| F-0202 | Send a queued message at once: a running command goes to the background | During `sleep 60` the message is in a request within a second, and the command goes on | common | CC-141 |
| F-0203 | Esc stops the turn at once; what was finished stays | The command's processes are gone within two seconds, the draft and unread messages are back, and the next prompt works | core | CC-136 |
| F-0204 | The agent ends a turn only when the work is done, or says what is missing | An empty answer, an announced step that wasn't taken and an open to-do list each lead to another request; a question to you doesn't | core | ours |
| F-0205 | The agent notices when it repeats itself | The same call with the same result three times changes what the model is told; nothing runs forever without a limit | core | ours |
| F-0206 | Every turn ends with a receipt: which command proved the work, what nobody checked, what the reviewer said, files, tokens, dollars | When the model says "tests pass" without a command that did, the receipt shows it as not checked; with one it names the command and its exit code | core | AG-028 AG-044 |
| F-0207 | After changes a reviewer who hasn't seen the work checks it once against the task | A planted mistake that passes the tests is named, and repaired before the receipt | core | AG-006 |
| F-0208 | Our own instructions and tools stay under 4,000 tokens, and `/context` says what your own set-up adds to every call | The first request of an empty project is below the limit; a home folder with 60 skills and long instructions starts without a word about it, and `/context` names them with their tokens | core | ours |
| F-0209 | A task of 20 steps that edits and tests in the project needs no permission question with the settings we ship | A scripted task of that kind ends without one | core | ours |
| F-0210 | Characters nobody can see are taken out of a prompt, and you are told | Text with hidden signs reaches the model without them, and a line says so | common | CC-166 |
| F-0211 | The agent has a folder for its own temporary files | Writing there needs no question, and the folder is deleted together with the session | niche | CC-753 |
| F-0212 | Move a session to another folder with `/cd` | The next command runs there, and that folder's settings and instructions count after trust | common | CC-199 CC-750 CX-104 |
| F-0213 | See a likely next prompt in grey, and take it with Tab | It appears after an answer, costs what the receipt says, and is never sent by itself | common | CC-090 CC-158 CC-462 CC-1154 |
| F-0214 | Get one line about where things stand when you come back | It appears after three minutes away, or with `/recap`, and isn't part of the conversation | common | CC-159 CC-217 CC-346 CC-1148 CX-099 |
| F-0215 | Let the agent ask you one thing at a time before it plans | It asks nothing the project already answers in a scripted case | niche | AG-049 |

## Money

| ID | What a person can do or notice | What a test must see | Tier | Sources |
|---|---|---|---|---|
| F-0216 | Tokens, dollars and the share read from the cache are always on screen, agents included | The numbers equal the sum of what the scripted server reported, to the cent | core | CC-1329 CX-222 OC-150 AG-065 |
| F-0217 | See with `/usage` which agent, model, skill and server spent what | The parts add up to the total | core | CC-189 CC-820 |
| F-0218 | Set a limit for a session, a day or a month; the work stops before it is crossed | With several agents or sessions at once the next call is not made, everything finished is kept, and you read until when the limit holds and how to go on; on a new day or with a higher limit the work goes on where it stopped | core | ours |

## Long conversations

| ID | What a person can do or notice | What a test must see | Tier | Sources |
|---|---|---|---|---|
| F-0219 | Make room with `/compact`, and say what matters | The next request begins with the summary, has your prompts word for word and is smaller; your remark is in the request for the summary | core | CC-177 CC-738 CX-098 |
| F-0220 | Long conversations make room by themselves and go on with the task | A session larger than the window ends its task without an error | core | CC-333 CC-739 CC-1327 CC-1328 CX-200 OC-122 |
| F-0221 | The summary is prepared while the work goes on, so that nothing waits for it | At the limit no request waits for a summary | common | CC-418 CC-456 CC-740 OC-123 |
| F-0222 | Choose when that happens and what a summary keeps | With `atPercent: 50`, it comes at half of the window, and what you want kept is in the request for the summary | common | CC-085 CC-334 CC-1036 CC-1057 CC-1186 CX-169 |
| F-0223 | A summary keeps the instructions, the plan, the to-do list, used skills, running commands and changed files | The request after it has each of them, and the instructions as they are on disk now | core | CC-684 CC-730 CC-741 |
| F-0224 | You can read the summary, and the whole conversation stays in the file | The screen shows it, and the messages before it can still be opened and searched | core | ours |
| F-0225 | See with `/context` what fills the window, file by file and tool by tool | The parts add up to the total, and the largest ones come with advice | core | CC-188 CC-742 |

## Agents

| ID | What a person can do or notice | What a test must see | Tier | Sources |
|---|---|---|---|---|
| F-0226 | The agent hands a part to another agent, which works in a context of its own and brings back one result | The next request of the main one has the result and none of the steps | core | CC-272 CC-689 CX-133 |
| F-0227 | Several agents work side by side | Two that were started in one answer overlap in time, and both results arrive | core | CC-702 |
| F-0228 | You can go on typing while agents work | A second prompt gets its answer while an agent runs, and the result arrives without anybody asking for it | core | CC-701 OC-072 AG-020 |
| F-0229 | Agents to search, to plan and to do a whole part are there from the start | The ones that search and plan have no tool that changes a file, and each can be started by name | core | CC-687 CC-688 CC-1033 CC-1100 CX-187 OC-110 |
| F-0230 | Start an agent by naming it with `@name` | `@reviewer look at this` starts that one | core | CC-690 |
| F-0231 | An agent never has more rights than the session, and its questions say who asks | What is refused to the session is refused to every agent, by a rule and by a hook | core | CX-190 AG-062 |
| F-0232 | Limit how many run at once and how deep agents may start agents | One more than the limit waits, one level deeper gets a clear refusal | common | CC-703 CC-1189 CC-1194 CX-189 OC-112 AG-023 |
| F-0233 | Agents use the model you chose for them, and starting many asks first, with the price | With a cheap model set, their requests go to it; more than the limit asks once | core | CC-1276 CC-1278 CC-1279 |
| F-0234 | Send a finished agent more work | Its next request has all of its earlier messages | common | CC-289 CC-704 |
| F-0235 | Tell a running agent something, or stop it alone | The text is in its next request and in no other; after stopping one of four, the other three go on | core | AG-015 AG-016 |
| F-0236 | Let a copy of the whole conversation do a side task | Its first request begins with the same messages, byte for byte, so that the cache counts | common | CC-706 CC-1170 |
| F-0237 | Let an agent work in a copy of its own, so that its changes come to you as one piece | Its edit is not in your folder until you take it, and a copy without changes is removed | common | CC-699 |
| F-0238 | Give every agent of a run some more instructions | They are in each agent's request and not in the main one | niche | CC-054 |
| F-0239 | Ask something beside the work with `/btw`, without changing the conversation | The next request of the main work doesn't have it, and the work went on meanwhile | common | CC-160 CC-216 CX-075 CX-102 OC-045 AG-037 |

## The swarm

| ID | What a person can do or notice | What a test must see | Tier | Sources |
|---|---|---|---|---|
| F-0240 | Split a large job with `/swarm`: a plan with parts, files, checks and price, and nothing starts before your yes | For three broken packages the plan has three parts without a shared file, each with its check, and a price; Esc leaves everything as it was | core | AG-001 AG-003 |
| F-0241 | Only you start a swarm; the agent can suggest one | Over 20 broad prompts no swarm starts by itself | core | AG-002 |
| F-0242 | A job that can't be split into two parts that can be checked apart is done by one agent, and one that a swarm wouldn't do clearly sooner is left to one agent unless you say otherwise; you are told what both would take | A one-line fix gets no swarm; three small parts start nothing with `--yes` | core | ours |
| F-0243 | Each worker that writes has its own copy of the project, with your unsaved work in it | Every worker sees a change that isn't committed, and your files are byte for byte the same until you take the result | core | AG-010 |
| F-0244 | A part counts only when its check passed when we ran it | A worker that says "done" with a failing check doesn't land, and neither does one that deleted the test | core | ours |
| F-0245 | Finished parts are joined one at a time; you take the result with `/swarm apply` or throw it away | Two parts that collide end in one right result or a clear failure, never in lost lines; after `/swarm discard` nothing of it is left | core | ours |
| F-0246 | Follow it in one line under the prompt, or whole: parts, state, cost, the worker you look at | The line changes within a second, `N of M` equals the parts that landed, and everything works with the keyboard on 80×24 | core | AG-011 AG-012 AG-013 |
| F-0247 | Ask for the state or change the goal while the workers go on | An answer comes and no worker pauses; a changed goal is in the next request of the workers it concerns | core | AG-008 |
| F-0248 | What one worker found out helps the others | A note of one is in the next request of another, and what came before in that request is unchanged | common | AG-004 |
| F-0249 | A worker that waits costs nothing | In ten minutes of waiting it sends no request | core | AG-005 |
| F-0250 | Choose the model of the workers and of the lead | Their requests go to the chosen ones | core | AG-009 |
| F-0251 | Workers of a swarm share the start of their requests, so that a provider's cache pays for it once | The first worker starts alone until its answer begins, and the start of all requests is byte for byte the same | common | CC-1311 |
| F-0252 | A worker that died or hangs is noticed by the program within five seconds, without a model call | After its task is killed, the part is started again or marked, and the run ends | core | CC-1035 AG-007 |
| F-0253 | At a provider's limit fewer workers go on, and all return by themselves | After a 429 with a time, no part has failed | core | AG-018 |
| F-0254 | A swarm has a price limit that you see before the start | At the limit it pauses with everything kept, at most one request for each worker above it | core | ours |
| F-0255 | A swarm goes on after a crash or a restart | After `kill -9`, no part that landed is done again | core | ours |
| F-0256 | Do the same thing to many files with one sentence, and get one result for each | 30 files give 30 results in their order, each in the form you asked for | common | CC-226 CC-855 AG-025 |
| F-0257 | Start a swarm from a script and tell from the exit code whether everything landed | `blinkcode swarm "…" --yes --json` ends with 0 only when every check passed | common | ours |
| F-0258 | Let several tries compete and take the best one | The price of all tries is shown first; of three scripted ones the one that passes its check is taken, and the others are removed | niche | ours |
| F-0259 | Run a saved script that starts agents one after the other or side by side, after you saw it | A script with three agents side by side gives three results; stopped and started again, it repeats none that ended | common | CC-225 CC-288 CC-389 CC-397 CC-557 CC-851 CC-852 CC-853 CC-854 CC-1143 CC-1310 CC-1400 |
| F-0260 | Get a report with sources, checked by several agents | Each statement of a scripted run has a link | niche | CC-856 |
| F-0261 | Let named agents share a list of parts, talk to each other and stop when they are asked | One takes a part, the others see whose it is, and a message reaches one of them only | niche | CC-709 CC-710 CC-712 CC-1161 |

## Work that goes on without you

| ID | What a person can do or notice | What a test must see | Tier | Sources |
|---|---|---|---|---|
| F-0262 | Send a session to the background and close the terminal: it goes on | After the terminal is gone the work ends, and opening it again shows the end | core | CC-064 CC-215 CC-372 CC-840 CC-844 CC-1080 AG-033 |
| F-0263 | List, open, read and stop such sessions from the shell | `blinkcode agents --json` has it with its state and what it waits for; its output can be printed; after `stop` it can still be resumed | common | CC-018 CC-019 CC-020 CC-021 CC-754 CC-843 |
| F-0264 | Remove one with its worktree, never with work that isn't saved elsewhere | One without changes is gone with its folder; one with commits that weren't pushed is refused and named | common | CC-022 |
| F-0265 | A session in the background can move to a newer version of the program | It has a new process and the same history | niche | CC-023 |
| F-0266 | A session in the background works in a copy, so that it doesn't disturb your files | Your folder is unchanged after its run | common | CC-560 CC-845 |
| F-0267 | Start a plain command in the background and find it in the same list | Its output can be read there | niche | CC-065 CC-841 |
| F-0268 | Sessions on this computer can send each other a message, which never counts as your yes | The text of one is in the next request of the other, marked with its sender | niche | CC-238 CC-362 CC-422 CC-860 CC-862 CC-1203 CC-1204 |
| F-0269 | Give a goal with `/goal`: the agent goes on until it is proved, impossible, or the limit is reached | With one failing test it goes on; with a goal nobody can reach it stops and says why; it never passes the budget; on the screen a row shows how far it is, and Esc lets it rest | common | CC-224 CC-859 CC-1179 CX-094 CX-136 OC-060 AG-057 |
| F-0270 | Repeat a prompt every few minutes with `/loop`, or when the agent thinks it is time | `/loop 1m say hi` starts one turn each minute, and Esc ends it, on the screen too while it waits; without a time the agent names the next one | core | CC-223 CC-857 CC-1188 CX-095 |
| F-0271 | Plan a prompt for a time or at fixed times in this session | A single one runs once and is gone; after a resume the others are still there; `/schedule` on the screen lists them and takes one away | common | CC-286 CC-858 CC-1095 AG-055 |
| F-0272 | Run a prompt at fixed times without an open session, with rights you gave it once | A job of one minute runs twice in two minutes, and does nothing it wasn't allowed | niche | OC-080 AG-056 |

## Worktrees and Git

| ID | What a person can do or notice | What a test must see | Tier | Sources |
|---|---|---|---|---|
| F-0273 | Work in a new Git worktree with `--worktree`, or move there with `/worktree` | Changes are in the new folder on a branch of its own, and the main folder is clean | core | CC-062 CC-558 CC-559 CC-846 CX-016 CX-103 OC-055 |
| F-0274 | A new worktree has what the project needs: files Git ignores that you listed, such as `.env`, and large folders such as `node_modules` without copying them | A listed `.env` is there with its rights, one that isn't listed is named, and `node_modules` is cloned or linked | common | CC-562 CC-563 CC-848 |
| F-0275 | Worktrees without changes are removed, and others never without a yes | After leaving a clean one its folder is gone, and one with changes asks | common | CC-847 |
| F-0276 | A session in a worktree can't change the main folder by mistake | An edit there is refused, and the message names the worktree | common | CC-849 |
| F-0277 | The agent commits and opens pull requests in the way of the project | The message follows the project's own; the line about us is there, and gone when you switch it off | core | CC-327 CC-328 CC-329 CC-419 CC-972 CC-1054 CC-1106 |
| F-0278 | Take a change to a finished pull request: commit, push, open, follow the checks, repair | With a scripted `gh`, a failing check leads to a repair and a push, and nothing is merged without your yes | common | CC-228 CC-229 CC-1130 |
| F-0279 | Review changes with `/review`: a branch, a commit, a pull request or what isn't committed | A planted mistake is named with file, line and how it fails; no file changes, and nothing is posted without a yes | core | CC-194 CX-096 OC-129 |
| F-0280 | A project's own rules for reviews count, and you choose the model | A rule in `AGENTS.md` changes what is named, and the request goes to the model you chose for reviews | common | CX-205 |
| F-0281 | Look for security problems in a branch | A planted injection is named, and a repository without a remote gets a clear message | common | CC-195 |
| F-0282 | Let the agent make a change simpler without changing what it does | The tests pass before and after, and the change is smaller | common | CC-196 |
| F-0283 | The agent starts your app to prove a change, and remembers how | The commands it found are used again the next time without looking for them | common | CC-227 |
| F-0284 | Get a report about how you use the program, made on this computer | The page is written from the session files, and nothing is sent | niche | CC-237 CC-825 |
| F-0285 | Name another repository the agent may read | It reads a file there, and can't change one | niche | OC-128 |

## Hooks

| ID | What a person can do or notice | What a test must see | Tier | Sources |
|---|---|---|---|---|
| F-0286 | Run your own commands at certain moments, set in the settings, a plugin, a skill or an agent, in the format of Claude Code | An unchanged Claude Code script stops a command; the same hook in two files runs once | core | CC-416 CC-610 CC-613 CX-180 CX-183 OC-106 |
| F-0287 | Choose for which tools a hook runs, by name, pattern or rule | `Edit\|Write` doesn't match `NotebookEdit`; `if: "Bash(git *)"` runs for `npm test && git push` | core | CC-611 CC-612 |
| F-0288 | Hooks for the start and end of a session, prompts, tools, questions, agents, summaries and the end of a turn | One hook for each event writes one line for each in a scripted session | core | CC-638 CC-639 CX-179 AG-066 |
| F-0289 | A hook before a tool can stop it, ask, or change its arguments | One hook stops a call, one makes it ask, one changes it: what runs is what the hook made of it, and the question shows that text | core | CC-629 |
| F-0290 | A hook after a tool can add something, or change what the model sees | The model gets the new text | core | CC-630 CC-631 CC-632 |
| F-0291 | A hook can answer a permission question in your place, never against a refusal | With a yes no question appears; with a refusal in the rules the call still fails | core | CC-604 CC-633 |
| F-0292 | A hook can stop a prompt or add to it | With exit code 2 no request is sent, and you see why; text a hook prints is in the request | core | CC-635 |
| F-0293 | A hook can say that the work isn't done yet | One exit code 2 gives one more request with its text, and after eight in a row the turn ends | core | CC-641 CC-1274 |
| F-0294 | A hook gets what happened as JSON and answers with JSON or an exit code | The input fits the published schema; 0 goes on, 2 stops, others are named and go on | core | CC-618 CC-619 CC-620 |
| F-0295 | A hook can give the model text | It is in the next request, and a very long one is in a file | common | CC-621 |
| F-0296 | A hook that takes too long is stopped | After its limit the work goes on and the line names the hook | common | CC-622 CC-1255 |
| F-0297 | Say that a hook that fails stops the action | A script that is missing stops the call | common | CC-623 CX-181 |
| F-0298 | A hook can run beside the work and wake the agent when it is done | The result of a long test arrives in a later request | common | CC-624 |
| F-0299 | A hook knows the folders of the project and the plugin, and can set variables for later commands | The folders it gets are the real ones, and a variable it wrote is seen by the next command | common | CC-625 |
| F-0300 | See with `/hooks` which hooks there are and where they come from; switch them off | Each has its file; with all off, only the company's run | common | CC-201 CC-373 CC-626 CC-627 |
| F-0301 | A changed hook counts without a restart, after you looked at it if it is the project's | A new one runs with the next call | common | CC-628 |
| F-0302 | A hook can be a web address | Its answer stops the call; when it fails the work goes on; only variables you named are sent | common | CC-315 CC-417 CC-614 |
| F-0303 | A hook can be a question to a small model, or a small agent | "No" at the end of a turn makes the agent go on | common | CC-615 CC-616 |
| F-0304 | A hook can be a tool of an MCP server | The tool gets the path of the changed file | niche | CC-617 |
| F-0305 | Hooks for the start and end of an agent | Both run once for each, with the same id | common | CC-644 |
| F-0306 | A hook when you are needed or a turn failed | It runs when a question waits, and with the kind of error when a provider fails | common | CC-642 CC-645 CC-1122 |
| F-0307 | Hooks before and after a summary | One before can stop it or add a wish; one after gets its text | common | CC-646 |
| F-0308 | Hooks for a changed file, a changed setting, a changed folder and a file of instructions that was read | Changing a watched file, a setting and the folder, and reading an instruction file, runs the hook of each once | common | CC-648 CC-649 CC-650 CC-651 |
| F-0309 | A hook when the model changes can refuse it | The next request still goes to the old one | niche | CC-647 |
| F-0310 | Hooks for a command before its text is put in, and before a line a skill runs | A stopped command sends no request, and a stopped line leaves no output in the text | niche | CC-636 CC-637 |
| F-0311 | Hooks can make and remove worktrees for projects without Git | The session works in the folder the hook printed, and the second hook runs when it is removed | niche | CC-652 |
| F-0312 | Hooks when a step is added or done, or a team member has nothing to do | With exit code 2 the step stays open | niche | CC-653 CC-654 |
| F-0313 | Hooks for a stopped turn, a refusal by the judge, a server's question, and the text on screen | Each runs in a scripted session; the one for the screen doesn't change what is saved | niche | CC-634 CC-643 CC-655 CC-656 |
| F-0314 | Run hooks that prepare a project once, with `--init` | They run and the program ends without a request | niche | CC-087 CC-640 |

## Records for companies

| ID | What a person can do or notice | What a test must see | Tier | Sources |
|---|---|---|---|---|
| F-0315 | Nothing about you is sent anywhere unless you set an address for it | In a recording of a whole session's network, only the model's address and what you asked for appear | core | CC-925 CC-1118 CC-1331 CC-1344 CC-1347 CX-224 OC-153 |
| F-0316 | Send metrics and events to your own collector in the OpenTelemetry format | One edit and one commit raise their numbers at a scripted collector | common | CC-916 CC-917 CC-926 CC-1157 CC-1217 CC-1218 CC-1220 CX-225 OC-152 |
| F-0317 | Events for prompts, tools, decisions and requests, with one id for a prompt | A turn with one tool gives each event with the same id | common | CC-918 CC-922 CC-1381 CC-1394 |
| F-0318 | Events for a change of mode, sign-ins, refusals, servers and plugins, for a company's records | Changing the mode gives one, and a refused command one that names the rule's kind | niche | CC-919 CC-927 CC-1378 |
| F-0319 | Follow a turn, its requests and its tools as one trace, also in the commands it starts | A tool's span is inside the turn's | niche | CC-921 CC-1030 CC-1237 CC-1348 |
| F-0320 | Add your own labels, headers from a command and client certificates | A label is on every number, the header reaches the collector, and one that asks for a certificate gets it | common | CC-435 CC-923 CC-924 CC-928 CC-1219 CC-1383 CC-1384 CC-1385 CC-1386 CC-1387 CC-1388 CC-1389 |
| F-0321 | Record whole requests and prompts when you say so | Without the setting no text of a prompt leaves; with it the collector gets the request | niche | CC-920 CC-1216 CC-1376 CC-1377 CC-1379 CC-1380 CC-1382 CC-1395 |
