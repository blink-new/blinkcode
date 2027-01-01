### Changed

- Without a network, a turn you wait for ends after half a minute instead of trying for hours. Your message stands in the line again, and Enter sends it. When the network is back sooner, it goes on by itself. Goals, loops, `-p` and long turns you have left alone go on trying.

### Fixed

- When Ollama or another server on your computer isn't running, the start page says so and how to start it, before you ask something. `/model` does the same.
