### Changed

- `--in-file` of `blinkcode login` and `blinkcode mcp add` is called `--save-in-file`. The old name still works.

### Fixed

- When you paste a key that several providers could have given out, Enter no longer picks "Another one", which led to an error about a settings file. An OpenAI key is known by its content and asks nothing, one that looks like DeepSeek's has DeepSeek marked, and for any other Enter says which number to press.
- The key of a provider that Blink Code doesn't know leads to one that works at once.
- A word typed on the first page is answered with what to press.
- `blinkcode login openai` with a file behind it shows the command that reads the key from that file. A key behind it is not repeated on the screen.
