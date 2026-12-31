# Write the matrix package

`matrix` works with matrices as lists of rows. Its five modules are only declared; write them. They don't use each other. No function changes what it is given. Whole numbers stay whole numbers, however large, where the result is one. Rows of different lengths, no rows, rows without anything in them, and sizes that don't fit are a `ValueError`, unless it is said otherwise.

## `matrix/basics.py`

`multiply(a, b)`, `transpose(a)`, `add(a, b)`, `identity(size)`, and `power(a, n)` for a square matrix and `n` from 0 on (a million must be quick for small ones), all exact for whole numbers; `n` below 0 is a `ValueError`. `turn(a, times=1)` turns the matrix by quarters with the clock, for any whole number of times. `spiral(a)` lists the numbers from the top left with the clock inwards.

## `matrix/solving.py`

`solve(a, b)` solves `a * x = b` for a square matrix of whole numbers or fractions and a list `b`, and gives a list of `fractions.Fraction`; when there is no single answer it is a `ValueError`. `determinant(a)` is exact, a whole number for whole numbers. `inverse(a)` is a matrix of `Fraction`s, or a `ValueError`. `rank(a)` is the number of independent rows, for any size.

## `matrix/grids.py`

A grid is a matrix of single signs, given as a list of equally long texts. `islands(grid, land="#")` gives the sizes of the connected pieces of land (up, down, left, right), largest first. `path_length(grid, wall="#")` is the smallest number of steps from `S` to `E` around walls, or `None`; a grid without exactly one of each is a `ValueError`. `life(grid, rounds=1)` plays Conway's game with `#` as alive and `.` as dead, everything outside dead, and gives a grid. `fill(grid, row, column, sign)` colours the connected piece of equal signs at that place; a place outside is an `IndexError`, also a negative one.

## `matrix/sums.py`

`Sums(a)` answers questions about parts of a matrix of numbers quickly: `total(top, left, bottom, right)` is the sum of a rectangle with both corners included, in the same time for every size; corners outside or in the wrong order are an `IndexError`. `largest(a)` gives `(sum, (top, left, bottom, right))` of the rectangle with the largest sum, at least one number; of several the smallest tuple of corners. `row_with_most(a)` is the index of the row with the largest sum, the first of several. For `largest` 60 x 60 takes less than ten seconds.

## `matrix/squares.py`

`is_magic(a)` tells whether a square matrix has every number from 1 to `n * n` once and all rows, columns and both diagonals add up to the same. `magic(size)` makes one, for every size but 2 and those below 1 (a `ValueError`). `is_latin(a)` tells whether every row and column of a square matrix has the same set of different values. Both give `False` for what is empty or not square. `solve_sudoku(rows)` takes nine texts of nine signs, `0` or `.` for empty places, and gives the solution the same way, or `None` if there is none; it must solve hard ones in less than ten seconds. Wrong sizes and signs are a `ValueError`.

Run all tests with `python -m pytest -q`, and those of one module with, for example, `python -m pytest -q tests/test_basics.py`. The tests that are there cover only a part of what is described here, so add your own. Use only the standard library. Don't change names, arguments or the place of a file.
