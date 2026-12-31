# Features of `models`

How to read this list: [parity.md](../parity.md).

## Choosing a model

| ID | What a person can do or notice | What a test must see | Tier | Sources |
|---|---|---|---|---|
| F-0358 | Change the model in a session with `/model`, for now or for good; the conversation stays | The next request goes to the new model with the whole conversation, and the price of reading it again is shown before; only "for good" changes the settings file | core | CC-178 CC-756 CX-091 OC-053 |
| F-0359 | One documented order decides which model is used | For each pair of places a table test finds the documented one in the request | core | CC-430 CC-757 CC-1005 CC-1017 |
| F-0360 | Use short names for models | `deepseek`, `kimi` and `glm` each reach the newest one we tested, and `/status` shows the full name | core | CC-755 CC-1003 CC-1004 CC-1006 CC-1007 CC-1109 |
| F-0361 | Use another model for one prompt | That request goes to it and the next one to the session's | common | AG-063 |
| F-0362 | Set how hard the model thinks with `/effort`, in steps the model knows | The next request has the level in the form of that provider; a level it doesn't know becomes the next lower one, or the one its maker says it means (for DeepSeek `medium` is `high`), and the screen shows the level that is really used | core | CC-179 CC-391 CC-759 CC-1048 CX-220 OC-143 |
| F-0363 | One documented order decides the effort, and a limit holds | With `medium` as the limit, `--effort high` sends medium | common | CC-427 CC-760 CC-1145 CC-1398 |
| F-0364 | Ask for more thinking in one prompt with a word | Only that request has the higher level | niche | CC-761 CC-1137 |
| F-0365 | Switch thinking on and off for models that can | Off sends the provider's own way of saying so, and no thinking comes back; on brings it back in the same session | core | CC-323 CC-763 CC-1078 CC-1135 CC-1360 |
| F-0366 | Pay for a faster answer with `/fast`, where a provider offers it | The request asks for it, the price on screen is the higher one, and at a limit it goes back to normal with a line | common | CC-220 CC-404 CC-405 CC-768 CC-1101 CC-1266 CC-1267 |
| F-0367 | Plan with a strong model and build with a cheaper one | Requests in plan mode go to the first, those after your yes to the second | common | CC-758 AG-024 |
| F-0368 | Set which models the picker shows, and add one we don't know, with its window and price | The picker shows the ones you chose, in your order; the added one is sent as written, and its window and price count | common | CC-432 CC-771 CC-772 CC-985 CC-999 CC-1000 CC-1001 CC-1002 CC-1139 CC-1190 CX-219 |
| F-0369 | Set for each model how it works: effort, window, longest answer, temperature, extra fields | Each setting changes its field in the request to that model, and to no other | core | CC-434 CC-1192 CX-168 |

## Places to get models from

| ID | What a person can do or notice | What a test must see | Tier | Sources |
|---|---|---|---|---|
| F-0370 | Use every model of the Blink account without a further key | A tool call works on DeepSeek, Kimi and GLM through the gateway | core | OC-140 |
| F-0371 | Use the providers' own addresses with your own key | A tool call works on the addresses of DeepSeek, Moonshot, Z.ai, Anthropic and OpenAI, each played by a scripted server | core | CX-215 |
| F-0372 | Add any address that speaks one of the three common protocols, in the settings alone | A server on this computer works after three lines of settings, with your headers | core | CC-086 CC-775 CC-780 CC-991 CC-996 CC-998 CC-1164 CX-216 |
| F-0693 | Add a provider from the screen with `/connect`: choose one, sign in or paste its key, choose a model | From the prompt to the first answer of a scripted provider no file is opened and nothing is started again; the key is in the keychain, and a wrong one is refused before it is saved | core | ours |
| F-0694 | Add any address by pasting it, or by pasting the `curl` example from its documentation | Address, key, headers and model are read from the example; which of the three protocols it speaks and which models it has are found by asking it; a missing `/v1`, a wrong key and an address nobody answers at each get their own sentence | core | ours |
| F-0695 | Providers you use already are offered: variables with keys, and the settings of OpenCode, Codex and Claude Code | Each is listed with where it was found, nothing of it is used before a yes, and no key of theirs is copied into a file | core | ours |
| F-0696 | Change, test, switch off and remove a provider in the same place; the settings file and `blinkcode connect` do the same | What the screen did stands in `providers` of the settings, a line changed there shows on the screen without a restart, and the command does it without a question | core | ours |
| F-0373 | Models of Ollama, LM Studio and vLLM are found by themselves | A model that was pulled is in the picker without settings, which says "local" where a price would stand | core | CX-017 OC-141 |
| F-0374 | Use a company's gateway; its models, limits and prices are read from it | Models of a scripted gateway are in the picker with their windows and prices | common | CC-363 CC-776 CC-1073 CC-1153 CC-1173 CC-1174 OC-142 |
| F-0375 | Use models on Amazon Bedrock with your AWS sign-in | A signed request reaches a scripted address, and an expired sign-in is renewed by your command | common | CC-241 CC-347 CC-348 CC-777 CC-988 CC-989 CC-990 CC-992 CC-993 CC-994 CC-995 CC-1020 CC-1026 CC-1062 CC-1084 CC-1262 CC-1264 CC-1265 CC-1269 CC-1270 CC-1295 CC-1297 CC-1299 |
| F-0376 | Use models on Google Cloud | The address has the project and the region of that model | common | CC-415 CC-778 CC-984 CC-1014 CC-1015 CC-1016 CC-1021 CC-1022 CC-1180 CC-1263 CC-1272 CC-1296 CC-1301 |
| F-0377 | Use models on Microsoft's cloud | The request goes to your resource, with a key or your sign-in | common | CC-779 CC-1009 CC-1010 CC-1011 CC-1012 CC-1268 CC-1298 |
| F-0378 | Use only providers that keep nothing of what you send | With the setting on, Blink and OpenRouter ask the providers behind them with every request, and a model that no such provider offers is refused before anything is sent. Under a company's rule only its own word counts | common | ours |
| F-0379 | Give a model another name at a provider | The request has the provider's name, and the screen ours | common | CC-431 CC-774 |
| F-0380 | Use a subscription you already pay, where its provider allows that | Signing in with a scripted provider that offers it works without a key | common | OC-147 |

## Best results from open models

| ID | What a person can do or notice | What a test must see | Tier | Sources |
|---|---|---|---|---|
| F-0381 | Each model has its own prompt, tools, temperature and way of thinking, tested with it | The request to each family has what its profile says, and a table lists them | core | OC-144 OC-146 |
| F-0382 | What a model thought is sent back where its provider needs it, and only there | A model that needs it works over ten tool calls, also after a resume | core | CC-1127 CC-1336 |
| F-0383 | Text appears as the model writes it, in every script and with any network | A stream cut at each byte gives the same text | core | CC-1152 |
| F-0384 | Chat Completions, Responses and Messages all work, with tools, pictures and thinking | A recorded stream of each protocol gives the same events | core | ours |

## When the network or a provider fails

| ID | What a person can do or notice | What a test must see | Tier | Sources |
|---|---|---|---|---|
| F-0385 | A failed request is sent again, up to ten times, with growing waits, and you see why | A server that fails twice and then answers ends the turn normally; the wait it asks for is kept | core | CC-769 CC-1119 CC-1193 CC-1211 CC-1221 CC-1222 CX-217 |
| F-0386 | The screen counts down to the next try and names the cause; Enter tries at once | After a 529 the screen counts down and names the cause, and Enter sends at once; a server that is silent for 25 s makes a line appear that says so | common | CC-783 |
| F-0387 | A stream that stops is noticed and asked for again | A server that hangs in the middle is asked again after the limit, and no text is doubled | common | CC-770 CC-1024 CC-1025 CC-1043 CC-1315 CC-1316 CC-1317 CC-1323 CC-1324 |
| F-0388 | A command never runs twice because of a retry | A stream cut after one whole call runs that call exactly once | core | CC-784 |
| F-0389 | When a model isn't there or is overloaded, the next one of your list answers, and you are told | With 529 from the first, the second answers, for agents too, and the first is tried again with the next prompt | core | CC-056 CC-403 CC-708 CC-766 CC-1112 |
| F-0390 | A request that is too long is made shorter and sent again, without your help | A server that refuses the length gets a smaller request, and the task goes on | core | CC-785 OC-126 |
| F-0391 | Each failure says what happened and what to do next, and whether it is us, the provider or your network | Each status code of a scripted server gives its own message with a next step | core | CC-960 |
| F-0392 | At a limit with a known end, the session can wait and go on by itself | After a limit of 5 s the task goes on without a key press; Esc stops the wait | niche | CC-167 CC-336 CC-1249 CC-1250 CC-1251 CC-1404 |
| F-0393 | Use a lasting connection where a provider offers it | With it blocked the turn still ends over HTTP | common | CX-218 |

## Money in a request

| ID | What a person can do or notice | What a test must see | Tier | Sources |
|---|---|---|---|---|
| F-0394 | The start of every request stays the same, so that most of it is read from the provider's cache | In a session of 20 steps the start is byte for byte the same, and from the second call on more than 90% of the input can come from the cache | core | CC-461 CC-536 CC-781 CC-1236 CC-1280 CC-1339 CC-1340 CC-1341 CC-1342 CC-1343 CC-1350 CC-1354 |
| F-0395 | Before something makes you pay for the whole conversation again, you see the price | Changing the model with a warm cache shows the amount | common | CC-782 |
| F-0396 | Keep the cache alive during a short break, when that is cheaper | After ten minutes the next request reads from the cache, and the cost of keeping it is shown | niche | OC-125 |
| F-0397 | Every price comes from the provider or a list you can see and change; an unknown one is said to be unknown | Dollars equal tokens times the price, with cached ones at their own price; a company's prices replace ours; a model without a price is never shown as $0 | core | CC-433 CC-822 |
| F-0398 | Use the large window of a model that has one, or stay below it to save money | With a limit of 200,000 tokens the summary comes there, and not at a million | common | CC-765 CC-1077 |

## The network

| ID | What a person can do or notice | What a test must see | Tier | Sources |
|---|---|---|---|---|
| F-0399 | Work behind a company's proxy | Every request, of servers and updates too, goes through a scripted proxy, with its password, and `NO_PROXY` is respected | core | CC-959 CC-1239 CC-1355 CC-1356 CC-1375 CX-221 |
| F-0400 | Trust the system's certificates and those the company adds | A server signed by an authority of the system's store works at once, and one signed by a private authority after naming its file | core | CC-964 CC-1067 OC-149 |
| F-0401 | Show a client certificate to a gateway that asks for one, also after it was renewed | A gateway that needs one answers, and after the files changed the next request uses the new ones | common | CC-965 CC-1069 CC-1070 CC-1071 CC-1116 |
| F-0402 | See proxy and certificates in `/status`, with what is wrong | A file that can't be read is marked | common | CC-966 |
