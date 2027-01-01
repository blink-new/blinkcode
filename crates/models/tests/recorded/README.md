Answers of real models. Those of `forms/` came another way and are described at the end. The three files beside this one were recorded through Blink's gateway on December 30, 2026, event for event, except that every id was replaced and only the provider that answered is named. Each is the answer to one request with one tool, `read_file`.

`live-check/` holds the events, not the bytes, of a first conversation of three turns with five models on the same day. What it shows, and what it doesn't:

- DeepSeek took its reasoning back beside a tool call, GLM and Kimi beside a text.
- Claude and GPT were not shown their reasoning again: the program that made these files lost blocks without visible text. `examples/live_check.rs` keeps them now.
- Claude read in turn 3 the 531 tokens written in turn 2, although the cache mark had moved on.
- GPT caches prompts from 1,024 tokens on, and these had at most 178. Kimi had 226 to 426 and read nothing from the cache either. Its maker says that the cache is stored in blocks and a smaller rest is not written, and names no size.

`examples/live_check.rs` ran on 2026-12-30, four turns with each of the five models and about 2,000 tokens in the first request. All took their reasoning back, also beside a tool call, and every answer had its price. Of the input, this much came from the cache:

| Model | Turn 2 | Turn 3 | Turn 4 |
|---|--:|--:|--:|
| Claude Haiku 5.5 | 2,807 of 2,933 | 2,931 of 3,064 | 3,062 of 3,196 |
| GPT-6 Luna | 2,005 of 2,087 | 2,084 of 2,161 | 2,158 of 2,216 |
| GLM 5.4 | 2,112 of 2,151 | 2,112 of 2,180 | 2,176 of 2,204 |
| DeepSeek V4.1 Flash | 2,304 of 2,405 | 2,304 of 2,497 | 2,304 of 2,570 |
| Kimi K3.2 Flash | 0 of 2,345 | 2,304 of 2,473 | 2,432 of 2,615 |

Kimi's second turn read nothing, and why is not proved. It isn't that a beginning must be seen twice: turn 3 read 2,304 tokens, of which more than a hundred had been sent only once before. It isn't the request either: each begins with the bytes of the one before. The gateway has two hosts for this model, and a cache belongs to one host or machine, so the likely reason is that turns 1 and 2 went to different ones. `live_check` prints the id of each answer, with which the gateway names the host.

`forms/` holds one conversation of two turns in each of the three forms, recorded with `examples/record.rs` through the Vercel AI Gateway on December 31, 2026 (Pacific time): a picture, a call of a tool, a thought and an answer.

| Form | Model | Effort | Where it thought |
|---|---|---|---|
| Chat Completions | DeepSeek V4.1 Flash 1214 | medium | before the call and before the answer |
| Responses | GPT-6 Luna | medium | before the call and before the answer |
| Messages | Claude Haiku 5.5 | low | before the answer |

There were two rounds. At low effort GPT-6 Luna thought only before its answer, and at medium effort Claude Haiku didn't think at all, so the files of Messages are from the first round and the others from the second. Claude Haiku beside a call is therefore not in here.

- Ids are replaced, and so is every text that is neither the answer nor a word of the protocol. Times and other numbers that aren't a place, a count of tokens or a price are 0. What a provider wants back unread says `sealed`.
- The requests went through a small program that adds the key. By its maker's word it passes bodies on byte for byte, speaks HTTP/1.1 on both sides and may cut an answer at other places than the gateway does. Headers aren't recorded.
- In Responses and Messages this gateway names the price only in `provider_metadata`, as a text, which is taken out here. A test puts made-up ones into a copy.
