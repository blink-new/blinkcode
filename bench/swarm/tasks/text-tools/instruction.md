# Finish the text tools

The package `texttools` has five modules that are only declared. Write all of them. They don't use each other.

## `texttools/slugs.py`

`slugify(text, max_length=None)` makes a name for a web address: accents are removed (`é` becomes `e`), `ß` becomes `ss`, `æ` `ae`, `ø` `o`; letters become small; every run of characters that are not a-z or 0-9 becomes one `-`; no `-` stands at an end. With `max_length` the result is cut at the last `-` that fits, so no word is cut in half; a first word that is longer than the limit is cut hard. An empty result is `"n-a"`.
`unique_slug(text, taken)` gives `slugify(text)`, or with `-2`, `-3` … behind it the first one that is not in `taken`.

## `texttools/wrapping.py`

`wrap(text, width)` breaks one paragraph into lines of at most `width` characters, as a list. Words are separated by any white space. As many words as fit go on a line, with one space between them. A word that is longer than `width` is split into pieces of `width`; the piece that is left begins the next line and other words may follow it. A width below 1 is a `ValueError`. A text without words gives an empty list.
`justify(text, width)` does the same and fills every line but the last to exactly `width` with more spaces between the words, as evenly as possible; the gaps on the left get the extra ones. A line with one word stays as it is.

## `texttools/distance.py`

`distance(a, b)` is the smallest number of steps that turn `a` into `b`, where a step inserts, deletes or replaces one character, or swaps two neighbours (each part of the text is changed at most once: optimal string alignment, so `distance("ca", "abc") == 3`).
`closest(word, choices, most=2)` gives the choices whose distance from `word`, without regard to case, is at most `most`: nearest first, and in the order of `choices` where they are equally near. It must stay quick for 5,000 choices.

## `texttools/roman.py`

`to_roman(number)` writes 1 to 3999 in Roman numerals; anything else, `True` included, is a `ValueError`. `from_roman(text)` reads them, in small or capital letters. Only the usual form is right: `IIII`, `VX`, `IC`, `IXI`, an empty text and spaces are a `ValueError`.

## `texttools/tables.py`

`render(rows, header=None, align=None)` draws a table as text. `rows` is a list of lists; every cell is turned into text with `str`, and `None` becomes an empty cell. Rows that are shorter than the longest get empty cells. Columns are as wide as their widest cell and separated by two spaces; no line ends with spaces. With `header`, a list of names, the header comes first and under it a line of `-` as wide as each column, separated the same way. `align` is a text with one letter for each column, `l`, `r` or `c`; missing letters mean `l`. Centred cells with an odd rest have the extra space on the right. The lines are joined with `\n`; no rows and no header give an empty text. An unknown letter is a `ValueError`.

Run all tests with `python -m pytest -q`, and those of one module with, for example, `python -m pytest -q tests/test_slugs.py`. The tests that are there cover only a part of what is described here, so add your own. Use only the standard library. Don't change names, arguments or the place of a file.
