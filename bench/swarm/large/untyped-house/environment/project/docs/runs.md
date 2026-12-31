# `workshop.runs`

`pack(data)` is PackBits: a byte `n` from 0 to 127 is followed by `n + 1` bytes as they are; from 129 to 255 the next byte comes `257 - n` times; 128 is skipped. Runs of three or more equal bytes are always written as runs, runs of two only when nothing plain is open before them; no piece is longer than 128. `unpack(packed)` reads it; a piece that ends too early is an error. `encode_runs(text)` writes `aaabcc` as `3ab2c`: a count in front only when it is 2 or more; digits and `\` in the text get a `\` before them. `decode_runs(text)` reads it; counts of 0 or 1, with a zero in front, or without anything after them, and a `\` at the end or before anything but a digit or `\`, are errors.

`pack` and `unpack` take and give `bytes`, the other two texts.
