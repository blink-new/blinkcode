# Not planned, or done differently

What we leave out, why, and what a person has instead. A person writes this list; everything else in the folder is a promise.

## They need another company's service

| What | Why not | What we do instead | Sources |
|---|---|---|---|
| Sessions, scheduled runs and reviews in Anthropic's or OpenAI's cloud | They run on that company's computers and are billed to its account | A session in the background on your own computer, `blinkcode -p` in your own CI, `/review` here | CC-028 CC-030 CC-031 CC-096 CC-245 CC-298 CC-322 CC-465 CC-863 CC-975 CC-980 CC-1031 CC-1117 CC-1136 CC-1240 CC-1241 CX-020 |
| Steering a session on this computer from a web page or a phone | It passes through that company's servers | SSH to the computer, and open the session there; nothing of ours opens a port | CC-029 CC-097 CC-384 CC-466 CC-861 CC-976 CC-1065 CC-1322 CX-039 AG-040 |
| Apps of those companies: desktop, phone, Slack, and links into them | They are other products | The terminal, and any editor that speaks the Agent Client Protocol | CC-098 CC-247 CC-310 CC-321 CC-353 CC-368 CC-369 CC-375 CC-380 CC-383 CC-385 CC-421 CC-526 CC-527 CC-528 CC-561 CC-977 CC-1044 CC-1093 CX-038 OC-136 |
| Accounts, catalogues and connectors that live in claude.ai or ChatGPT | They belong to a sign-in with that company | The same MCP servers and skills, added by their address | CC-299 CC-311 CC-312 CC-313 CC-314 CC-330 CC-331 CC-332 CC-354 CC-355 CC-377 CC-398 CC-538 CC-539 CC-682 CC-816 CC-1055 CC-1284 CC-1285 CC-1286 CC-1332 CC-1349 CX-186 |
| Pages, slides and designs hosted by claude.ai | They are kept on Anthropic's servers | A file on this computer, or a page in your Blink account | CC-246 CC-394 CC-1050 CC-1051 CC-1052 CC-1053 CC-1082 |
| Products on GitHub that approve changes in Anthropic's name | They are run and billed by Anthropic | `/review`, and our GitHub Action | CC-248 |
| Speaking with a model in real time | It works only with OpenAI's voice service | Dictation, with a service you choose | CX-088 |
| Another model after a refusal by Anthropic's safety checks | The checks and their signal are Anthropic's | A refusal is shown as what it is, and you can change the model | CC-537 CC-767 CC-1126 |
| Asking Anthropic about each web address before it is read | It tells that company which sites you read | Your own rules for domains, checked on this computer | CC-521 CC-929 |
| Sharing a session through OpenCode's site, its paid models and its team budgets | They are OpenCode's paid service | `/export`, the Blink account, and spending limits in the company's file | OC-127 OC-148 OC-158 |
| The models Google sells with Antigravity | They come with its subscription | The models of the Blink gateway, and your own keys | AG-064 |
| Files that were uploaded to Anthropic's file service | They exist only there | `-f` with a file on this computer | CC-093 |

## We do it differently, on purpose

| What | Why not | What we do instead | Sources |
|---|---|---|---|
| A server in the background that all windows share | A program that keeps running, holds a port and mixes versions is what people of those tools complain about | One process for each session; a session sent to the background is a process of its own | CC-024 CX-019 CX-119 CX-208 OC-004 OC-015 OC-016 OC-095 |
| A web page or a second computer as the screen, over a port | An open port is a way in | `blinkcode app-server` over standard input and output, which also works through SSH | CX-018 CX-056 CX-212 OC-018 OC-131 AG-039 |
| Plugins that run their code inside the program | Such code has every right the program has, and can slow or break it | Hooks, MCP servers and status lines, each a process of its own with the rights you saw | CC-326 CC-459 CC-896 CC-897 CC-898 CC-1227 OC-104 OC-105 OC-107 |
| Switches for unfinished features | What ships is finished, for everybody | Each part has a normal setting | CC-1099 CC-1102 CC-1312 CX-012 CX-034 |
| The agent starts a swarm by itself for large tasks | It spends many times the tokens without asking; two companies took it back | It suggests one, and you start it | CC-548 CC-556 CC-762 |
| Several commands for groups of agents: rounds of attack and repair, teams with fixed roles, a graph of who wrote to whom, copies of a worker | They cost more and showed no better result in the measurements we found | One `/swarm` with a fresh reviewer | AG-014 AG-019 AG-026 AG-027 |
| Panes of tmux or iTerm2 for agents, and a terminal inside the screen | It works in few terminals | The list of agents, where each opens in full; Ctrl+Z and your own terminal for the rest | CC-063 CC-091 CC-541 CC-711 OC-038 |
| Summaries made by the provider in a form nobody can read | They work with one provider, and you can't see what was lost | Our own summary, which every model can read and you too | OC-124 |
| A company gateway with its own sign-in, budgets and records | It is a server product, not a part of this program | Any gateway the company has, by its address, and the company's policy file | CC-032 CC-947 CC-1013 CC-1319 |
| A survey that asks how the session was | It interrupts, and it sends something about you | `/feedback`, when you want to say something | CC-406 CC-1103 CC-1151 |
| Switches that take away single protections or bring back older code | A guard with a switch for each part is none, and a second way to draw or send is a second place for mistakes | One tested way, and `bypass` for somebody who wants no questions | CC-1047 CC-1087 CC-1088 CC-1091 CC-1096 CC-1098 CC-1107 CC-1108 CC-1110 CC-1113 CC-1124 CC-1125 CC-1128 CC-1131 CC-1133 CC-1138 CC-1140 CC-1142 CC-1159 CC-1181 CC-1207 CC-1208 CC-1209 CC-1210 CC-1275 |
| A pet, a radio, stickers | They don't help the work | Small moments in the screen itself | CC-249 |
| Approving many documents at once | The program doesn't make piles of documents | One plan and one diff at a time | AG-043 |
| Videos of what the agent did in a browser | They are slow to make and nobody watches them whole | Pictures as evidence | AG-046 |

## Gone in the original too

| What | Why not | What we do instead | Sources |
|---|---|---|---|
| A second model that gives advice, the Landlock sandbox, an undocumented mode for short messages, and settings of an older major version | Their own makers have removed them, warn against them or don't explain them | Nothing is missing | CC-092 CC-095 CX-150 OC-096 |
