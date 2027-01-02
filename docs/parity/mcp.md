# Features of `mcp`

How to read this list: [parity.md](../parity.md).

## Servers

| ID | What a person can do or notice | What a test must see | Tier | Sources |
|---|---|---|---|---|
| F-0322 | Add a server that is a program on this computer | After `blinkcode mcp add x -- cmd` its tool answers a call | core | CC-026 CC-786 CX-029 CX-191 |
| F-0323 | Add a server with an address, with headers | The header reaches a scripted server, and its tool answers | core | CC-787 OC-012 OC-114 |
| F-0324 | Servers that still use the older SSE form, or WebSocket, work too | The tools of both are in the list | common | CC-788 |
| F-0325 | A server can be yours, the project's for everybody, or the project's for you | One name in all three places uses the closest one, and the list says so | core | CC-789 |
| F-0326 | `.mcp.json` of a project works as it is | A file made for Claude Code brings its server after your yes | core | CC-790 |
| F-0327 | Use variables in a server's settings, with a default | An address made from `${API:-http://…}` connects; a variable that is missing is named | core | CC-791 |
| F-0328 | A project's server starts only after you approved it, and you can take that back | It is listed as waiting, and its program doesn't run before the yes; after you take the yes back it waits again | core | CC-382 CC-393 CC-395 CC-792 |
| F-0329 | Bring servers for one run, or only those | A server from `--mcp-config` answers a call, and with `--strict-mcp-config` one from `.mcp.json` isn't there | common | CC-068 CC-069 |
| F-0330 | A server gets only the variables it needs, not all of yours | Its environment has the ones from its settings and none that looks like a key of something else | common | CC-1198 |
| F-0331 | Tools are called `mcp__server__tool`, in every rule, hook and list | The whole name counts there, also when a model has a shorter one. A name with other signs becomes one that every model accepts, and two never become the same | core | CC-793 CC-1034 |
| F-0332 | See servers, their state and tools in `/mcp`; switch one off, sign in, or start it again | A server that is switched off is gone from the next request, and from the next session; a sign-in starts from there; one that stopped answers again after a start from there | core | CC-187 CC-794 CX-109 OC-056 |
| F-0333 | Manage servers from the shell: add, list, look at, remove, sign in | A server that was added is in `list --json` with its state, and gone after its removal; a key in its settings is shown as its variable's name | common | CC-815 CC-1072 |
| F-0334 | Bring servers over from other programs | A server from Claude Desktop is there after a yes, and twice makes no double | common | CC-812 |

## Signing in

| ID | What a person can do or notice | What a test must see | Tier | Sources |
|---|---|---|---|---|
| F-0335 | Sign in to a server with the browser; the sign-in renews itself | A scripted server gets a call with a valid key, also after the first one ran out. The keys are in the keychain. On a computer without one they are in a file only you can read, and the sign-in names it | core | CC-795 CX-192 OC-115 |
| F-0336 | Sign in to a server over SSH by pasting an address | Without a browser, the pasted address ends the sign-in | core | ours |
| F-0337 | Use a client id, a port and scopes the company gave you | They are in the request to the sign-in page | common | CC-796 CC-1361 CC-1368 |
| F-0338 | Get headers from a command each time a server is connected | A new value is sent after a 401 | common | CC-797 |

## Using them

| ID | What a person can do or notice | What a test must see | Tier | Sources |
|---|---|---|---|---|
| F-0339 | Descriptions of server tools load only when they are needed; some can always be there | With 100 tools the first request has none of their descriptions, and one marked `alwaysLoad` is there | core | CC-798 CC-799 CC-1201 CC-1351 |
| F-0340 | Attach what a server offers with `@server:…`, or let the agent read it | Attached with `@` or read by the agent, the text is in the request | core | CC-283 CC-284 CC-800 CX-135 |
| F-0341 | Prompts of a server are commands | `/mcp__server__prompt a` sends its text | common | CC-801 |
| F-0342 | A server can ask you something, with a form or a page to open | What was typed reaches the server; a no does too; the form names the server, and a page opens only after a yes | common | CC-802 CX-195 |
| F-0343 | New tools of a server appear while it runs, and settings can be read again without ending the session | A tool added during a session can be used, and a server added to the file connects | common | CC-803 OC-017 |
| F-0344 | Use only some tools of a server | A tool that is left out is in no request | common | ours |
| F-0345 | A server can offer skills | One is listed with the server's name and asks before its first use | niche | CC-381 CC-681 |
| F-0346 | A server can wake the agent with a message, when you allowed that server to | A message of a scripted server starts a turn; one of another server doesn't | niche | CC-099 CC-293 CC-810 CC-1163 |
| F-0347 | What a server says about a tool (only reads, asks a person) is respected, and never lifts a rule | A tool that needs a person asks in `bypass` too, and one that says "only reads" is still judged by the rules | niche | CC-813 |

## When something goes wrong

| ID | What a person can do or notice | What a test must see | Tier | Sources |
|---|---|---|---|---|
| F-0348 | A slow or broken server never holds up the first prompt | A server that never answers delays the first request by at most a second, and is named | core | CC-282 CC-1200 CC-1362 CC-1363 CC-1370 CC-1372 CX-194 |
| F-0349 | Each server has a time limit for its start and its calls | A server that takes too long to start is named, and a call over the limit ends with an error the model can use | core | CC-807 CC-1202 CC-1373 CC-1374 OC-117 |
| F-0350 | A long call goes on in the background and shows its progress | The progress a server reports is on screen; after the limit the model goes on working and gets the result later | common | CC-808 CC-1111 CC-1199 |
| F-0351 | Long jobs of a server can be followed, answered and stopped | The result of a scripted job arrives, a question of the job reaches you, and Esc stops it at the server | niche | CC-809 CC-1369 CC-1371 CC-1402 |
| F-0352 | A lost connection comes back by itself, after sleep and after a restart of the server | A server that was restarted, and one whose connection died during sleep, answer the next call without anybody doing anything | core | CC-804 OC-118 |
| F-0353 | A huge result is cut and kept in a file | 60,000 characters give a short text with a path | common | CC-805 CC-1358 |
| F-0354 | Pictures in a result reach the model | The request has the picture | common | CC-806 |
| F-0355 | Tools with an unusual description are made to fit each model, or named and left out | A tool whose description has `anyOf` at the top works; one that nobody can read is missing with its reason, and the others work | niche | CC-814 CC-1191 |
| F-0356 | The list of tools is remembered, so that a server starts only when it is used | The second start of the program connects to nothing until a call | niche | CC-817 CC-1364 CC-1365 CC-1366 CC-1367 |

## Blink Code as a server

| ID | What a person can do or notice | What a test must see | Tier | Sources |
|---|---|---|---|---|
| F-0357 | Other programs can use our tools: `blinkcode mcp serve` | A client lists `Read` and calls it, inside the same rules as in a session | common | CC-811 CX-196 OC-119 |
