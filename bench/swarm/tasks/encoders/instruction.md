# Write the encoders

`encoders` turns bytes and texts into other forms and back. Its six modules are only declared; write them by hand, without `base64`, `binascii`, `zlib` and the like. They don't use each other. What can't be decoded is a `ValueError`.

## `encoders/bases.py`

`encode58(data)` and `decode58(text)` use the alphabet of Bitcoin (`123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz`): the bytes are one large number, and every zero byte at the front is one `1`. `encode32(data)` writes Crockford's base 32 (`0123456789ABCDEFGHJKMNPQRSTVWXYZ`), five bits for each sign from the front, the last group filled with zero bits, without padding. `decode32(text)` reads it: small letters, `O` as 0, `I` and `L` as 1 and hyphens anywhere are forgiven; filled bits that aren't zero and lengths that can't be are errors.

## `encoders/runs.py`

`pack(data)` is PackBits: a byte `n` from 0 to 127 is followed by `n + 1` bytes as they are; from 129 to 255 the next byte comes `257 - n` times; 128 is skipped. Runs of three or more equal bytes are always written as runs, runs of two only when nothing plain is open before them; no piece is longer than 128. `unpack(packed)` reads it; a piece that ends too early is an error. `encode_runs(text)` writes `aaabcc` as `3ab2c`: a count in front only when it is 2 or more; digits and `\` in the text get a `\` before them. `decode_runs(text)` reads it; counts of 0 or 1, with a zero in front, or without anything after them, and a `\` at the end or before anything but a digit or `\`, are errors.

## `encoders/numbers.py`

`write_uint(number)` writes a whole number that isn't negative in LEB128: seven bits in each byte, the lowest first, the top bit set on all but the last. `read_uint(data, at=0)` gives `(number, next place)`; an end in the middle is an error, and so are needless zero bytes at the end of a number. `write_int` and `read_int` do it for all whole numbers with zigzag: 0, -1, 1, -2 become 0, 1, 2, 3. `pack_list(numbers)` writes a sorted list of whole numbers as its length and then the first number (as `write_int`) and the distances (as `write_uint`); an unsorted one is an error. `unpack_list(data)` reads it; bytes that are left over are an error.

## `encoders/prefix.py`

Huffman codes. `lengths(counts)` takes a dict from symbol to how often it comes and gives a dict from symbol to the length of its code, in a way that the whole is as short as possible; a single symbol has length 1, and symbols that come 0 times are left out. `codes(lengths)` gives the canonical code of each as a text of 0 and 1: sorted by length and then by symbol, the first is all zeros, each next one is the one before plus 1, with zeros added when it is longer. Lengths that don't fit into one tree, or are below 1, are an error; a tree that isn't full is allowed. `encode(text)` gives `(lengths, bits)` with bits as a text of 0 and 1, `decode(lengths, bits)` the text; bits that end in the middle of a code or lead nowhere are an error.

## `encoders/dumps.py`

`dump(data, width=16)` shows bytes as lines like `00000010  48 65 6c 6c 6f 20 77 6f  72 6c 64 0a              |Hello world.|`: the place as eight hex digits, two spaces, the bytes in hex with one space between them and one more in the middle (after `width // 2` bytes; none when the width is below 2 bytes more than that, that is, only widths from 4 on have the gap), filled up with spaces to full width, two spaces, and between two `|` the signs from space to `~`, all others as `.`. Lines that are equal to the one before them are left out, with one line `*` for all of a row; the last line has the full length as eight hex digits. No bytes give an empty text. Lines are joined with `\n`. `undump(text)` gives the bytes back, from any `width`.

## `encoders/ciphers.py`

`shift(text, by)` moves the letters a-z and A-Z along the alphabet, around at its end, and leaves the rest. `vigenere(text, key, back=False)` shifts each letter by the letters of the key in turn (`a` is 0, in any case); other signs stay and use up no letter of the key; a key with anything but the letters a-z and A-Z, or none, is an error. `rail(text, count)` writes the signs down and up over `count` lines, like `/\/\`, and gives the lines one after the other; `unrail(text, count)` undoes it; a count below 1 is an error. `morse(text)` writes letters and digits in Morse code with `.` and `-`, one space between signs and ` / ` between words (any white space); anything else is an error. `unmorse(text)` gives capital letters back.

Run all tests with `python -m pytest -q`, and those of one module with, for example, `python -m pytest -q tests/test_bases.py`. The tests that are there cover only a part of what is described here, so add your own. Use only the standard library. Don't change names, arguments or the place of a file.
