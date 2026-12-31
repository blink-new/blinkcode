Answers of real models, recorded through Blink's gateway on December 30, 2026, event for event, except that every id was replaced and only the provider that answered is named. Each is the answer to one request with one tool, `read_file`.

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
