### Fixed

- When Ollama or another server on your computer isn't running, Blink Code tries once more after a second and then says what to start. Before, it tried for ten minutes. With `--fallback-model` the next model takes over at once.
- "Trying again (1 of 11)" no longer becomes "2 of 12" and "3 of 13": the number of tries never grows.
