### Added

- `blinkcode connect` and `/connect` use models from a server of your own, such as vLLM, LiteLLM or llama.cpp: give its address, and its key if it needs one, choose its models and a name. In a session the new model answers at once.
- "Use my own server" is a way on the first page, and where a session gets no answer any more.
- A server you have connected can be changed or removed in the same place: its models, its key, its address. When it moves to another host, its old key is forgotten and never sent there.
- `keyHeader` takes a word before the key, such as `Authorization: Bearer`.
- A `curl` example from the documentation of a server is enough to connect it: paste it into the first page, or write `blinkcode connect` in front of it.
- A key that stands in an address, such as `?api_key=…`, never gets into your settings.
- A model of your own provider can have a `protocol` of its own, for a proxy with models of several makers. `blinkcode connect` tries the form of their maker for Claude and GPT, and goes back to the usual one where the server refuses it.
- A server behind LiteLLM answers also when LiteLLM lets a model rest after a refusal.
