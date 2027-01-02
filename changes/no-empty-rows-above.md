### Fixed

- With `--inline`, a terminal that is slow to say where its cursor is, on a busy computer or over a slow line, no longer gets a window full of empty rows above the conversation. The first frame doesn't wait for that answer any more.
- With `--inline`, the prompt and the rows around it no longer blink while an answer is written, in terminals that can't show whole frames, such as tmux 3.4.
