# `workshop.dumps`

`dump(data, width=16)` shows bytes as lines like `00000010  48 65 6c 6c 6f 20 77 6f  72 6c 64 0a              |Hello world.|`: the place as eight hex digits, two spaces, the bytes in hex with one space between them and one more in the middle (after `width // 2` bytes; none when the width is below 2 bytes more than that, that is, only widths from 4 on have the gap), filled up with spaces to full width, two spaces, and between two `|` the signs from space to `~`, all others as `.`. Lines that are equal to the one before them are left out, with one line `*` for all of a row; the last line has the full length as eight hex digits. No bytes give an empty text. Lines are joined with `\n`. `undump(text)` gives the bytes back, from any `width`.

Data are `bytes`, a dump is a text.
