# `workshop.passwords`

`problems(password, name="", forbidden=())` gives a list of what is wrong with a password, in this order, or an empty one: `"short"` (fewer than 10 characters), `"long"` (more than 72 bytes in UTF-8), `"case"` (no small or no capital letter), `"digit"` (no digit 0-9), `"name"` (holds the name, if that has at least 3 characters, in any case, forwards or backwards), `"repeat"` (one character four or more times in a row), `"run"` (four or more characters that follow each other in the alphabet or as digits, up or down, in any case, such as `4321` or `aBcD`; `9` and `0` are no neighbours), `"forbidden"` (is one of `forbidden`, in any case).

Everything is a text. Forbidden words can be anything that can be gone through once.
