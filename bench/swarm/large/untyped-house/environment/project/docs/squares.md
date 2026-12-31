# `workshop.squares`

`is_magic(a)` tells whether a square matrix has every number from 1 to `n * n` once and all rows, columns and both diagonals add up to the same. `magic(size)` makes one, for every size but 2 and those below 1 (a `ValueError`). `is_latin(a)` tells whether every row and column of a square matrix has the same set of different values. Both give `False` for what is empty or not square. `solve_sudoku(rows)` takes nine texts of nine signs, `0` or `.` for empty places, and gives the solution the same way, or `None` if there is none; it must solve hard ones in less than ten seconds. Wrong sizes and signs are a `ValueError`.

A square that is given is a sequence of sequences: of whole numbers for `is_magic`, of anything that can be in a set for `is_latin`. `solve_sudoku` takes a sequence of texts.
