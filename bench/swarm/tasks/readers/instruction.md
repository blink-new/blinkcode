# Write the readers for five small formats

`readers` reads small text formats. Its five modules are only declared; write them. They don't use each other. Every reader raises `ValueError` for what it can't read, unless something else is said, and the message of the error names the line where there are lines.

## `readers/ini.py`

`parse(text)` reads settings into a dict of dicts. `[name]` begins a section; keys before the first one are in the section `""`, which is there only if it has keys. `key = value` or `key: value`, whichever sign comes first; spaces around both are dropped; keys are made small, section names are kept. Lines that begin with `#` or `;` and empty lines are skipped. A line that begins with a space or tab goes on with the value before it, joined with one `\n`, without its spaces at both ends. A value in double quotes loses them and keeps its spaces; inside, `\"`, `\\` and `\n` mean a quote, a backslash and a line break. The same section twice is one section. The same key twice in it, a line without a sign, an empty key and a section without `]` are errors that name the line, such as `line 3`.

## `readers/rows.py`

`read_rows(text, separator=",")` reads comma separated values into a list of lists of texts, as RFC 4180 says: a field in double quotes may hold separators, line breaks and doubled quotes. Lines end with `\n`, `\r\n` or `\r`; the last one may end without. An empty line is a row with one empty field, but a line break at the very end begins no new row, and an empty text has no rows. Text after a closing quote, a quote in the middle of an unquoted field, and a quote that is never closed are errors naming the line on which the field began. `write_rows(rows, separator=",")` writes them, with `\n` after each row; only fields that need quotes get them: those with a separator, a quote, a line break, or a space at an end. `None` is written as an empty field.

## `readers/durations.py`

`parse_duration(text)` gives the seconds of a time such as `1h 30m`, `2d4h`, `90s`, `1.5h` or `250ms` as a float. Units: `w`, `d`, `h`, `m`, `s`, `ms`, in this order, each at most once, with or without spaces between number and unit and between the parts; small or capital letters. Only the last number may have a fraction. A plain number means seconds. A `-` at the front makes all of it negative. Everything else is an error, an empty text too. `format_duration(seconds)` writes it back with the largest units first and none that is zero, such as `1d 2h 3s`; parts below a second as `ms`, rounded to whole ones (halves away from zero); `0s` for nothing; `-` in front when negative. Weeks are not used.

## `readers/versions.py`

Semantic versions. `parse_version(text)` gives a tuple `(major, minor, patch, pre, build)`: three numbers without needless zeros, `pre` a tuple of the parts after `-` (parts of digits only as `int`, without needless zeros, others as text), `build` the text after `+` or `""`. A `v` at the front is allowed. `compare(a, b)` gives -1, 0 or 1 by the rules of semver.org: a version with `pre` comes before the same without; numbers are compared as numbers and come before texts; more parts win when all before are equal; `build` doesn't count. `satisfies(version, wanted)` tells whether a version fits a list of conditions separated by spaces, all of which must hold (none at all is a `ValueError`): `>=1.2.3`, `>`, `<`, `<=`, `=` or nothing for equal, `^1.2.3` (up to the next change of the first number that is not zero) and `~1.2.3` (up to the next minor version). `*` fits every version without `pre`. A version with `pre` fits only if one of the conditions names the same three numbers with a `pre`.

## `readers/queries.py`

`parse_query(text)` reads the part of an address after `?` into a dict. A `?` at the front is dropped. Pairs are separated by `&`; empty ones are skipped. `+` means a space and `%C3%A9` the bytes of UTF-8; a `%` without two hex digits stays as it is, and bytes that are not UTF-8 become `\ufffd`. A name without `=` has the value `""`. A name that ends in `[]` always gives a list, without the `[]` in the name; any other name that comes more than once keeps its last value. `a[b]=1` and `a[b][c]=1` give dicts inside dicts, up to five deep; what is deeper is a `ValueError`, and so is a name used both as a value or list and as a dict. `build_query(data)` is the way back, in the order of the dict: spaces as `+`, everything but letters, digits and `-._~` as `%XX` with capital letters, also in names, but the brackets it adds itself stay readable; `None` leaves a name out, `True` and `False` become `true` and `false`.

Run all tests with `python -m pytest -q`, and those of one module with, for example, `python -m pytest -q tests/test_ini.py`. The tests that are there cover only a part of what is described here, so add your own. Use only the standard library. Don't change names, arguments or the place of a file.
