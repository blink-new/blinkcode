# `workshop.tables`

`render(rows, header=None, align=None)` draws a table as text. `rows` is a list of lists; every cell is turned into text with `str`, and `None` becomes an empty cell. Rows that are shorter than the longest get empty cells. Columns are as wide as their widest cell and separated by two spaces; no line ends with spaces. With `header`, a list of names, the header comes first and under it a line of `-` as wide as each column, separated the same way. `align` is a text with one letter for each column, `l`, `r` or `c`; missing letters mean `l`. Centred cells with an odd rest have the extra space on the right. The lines are joined with `\n`; no rows and no header give an empty text. An unknown letter is a `ValueError`.

A cell and a name in the header can be anything at all. Rows, their cells and the header can be anything that can be gone through once. `align` is a text, or nothing.
