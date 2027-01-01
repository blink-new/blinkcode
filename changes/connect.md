### Added

- `blinkcode connect` and `/connect` use models from a server of your own, such as vLLM, LiteLLM or llama.cpp: give its address, and its key if it needs one, choose its models and a name. In a session the new model answers at once.
- "Use my own server" is a way on the first page, and where a session gets no answer any more.
- A server you have connected can be changed or removed in the same place: its models, its key, its address. When it moves to another host, its old key is forgotten and never sent there.
- `keyHeader` takes a word before the key, such as `Authorization: Bearer`.
