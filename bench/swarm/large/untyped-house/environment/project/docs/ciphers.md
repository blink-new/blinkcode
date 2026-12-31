# `workshop.ciphers`

`shift(text, by)` moves the letters a-z and A-Z along the alphabet, around at its end, and leaves the rest. `vigenere(text, key, back=False)` shifts each letter by the letters of the key in turn (`a` is 0, in any case); other signs stay and use up no letter of the key; a key with anything but the letters a-z and A-Z, or none, is an error. `rail(text, count)` writes the signs down and up over `count` lines, like `/\/\`, and gives the lines one after the other; `unrail(text, count)` undoes it; a count below 1 is an error. `morse(text)` writes letters and digits in Morse code with `.` and `-`, one space between signs and ` / ` between words (any white space); anything else is an error. `unmorse(text)` gives capital letters back.

Everything is a text or a whole number, and `back` is yes or no.
