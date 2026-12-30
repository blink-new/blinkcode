Answers of real models, recorded through Blink's gateway on December 30, 2026, event for event, except that every id was replaced and only the provider that answered is named. Each is the answer to one request with one tool, `read_file`.

`live-check/` holds the events, not the bytes, of a first conversation of three turns with five models on the same day. What it shows, and what it doesn't:

- DeepSeek took its reasoning back beside a tool call, GLM and Kimi beside a text.
- Claude and GPT were not shown their reasoning again: the program that made these files lost blocks without visible text. `examples/live_check.rs` keeps them now.
- Claude read in turn 3 the 531 tokens written in turn 2, although the cache mark had moved on.
- GPT caches prompts from 1,024 tokens on, and these had at most 178. Kimi had 226 to 426, and its maker names 256 as the smallest; nothing was read from the cache there, and this is too short to say why.
