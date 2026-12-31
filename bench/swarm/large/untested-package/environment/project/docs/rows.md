# `everyday.rows`

`read_rows(text, separator=",")` reads comma separated values into a list of lists of texts, as RFC 4180 says: a field in double quotes may hold separators, line breaks and doubled quotes. Lines end with `\n`, `\r\n` or `\r`; the last one may end without. An empty line is a row with one empty field, but a line break at the very end begins no new row, and an empty text has no rows. Text after a closing quote, a quote in the middle of an unquoted field, and a quote that is never closed are errors naming the line on which the field began. `write_rows(rows, separator=",")` writes them, with `\n` after each row; only fields that need quotes get them: those with a separator, a quote, a line break, or a space at an end. `None` is written as an empty field.

What can't be read is a `ValueError`, unless something else is said, and its message names the line where there are lines.
