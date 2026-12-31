# `workshop.fleet`

`Fleet(size, ships)` is one side of a game of battleships on `size` x `size` squares named like `B7` (letters for columns from `A`, numbers for rows from 1; size at most 26). `ships` is a dict from name to `(first square, length, "right" | "down")`. Ships that leave the board, or touch another one, also at a corner, are an error. `shoot(square)` gives `"miss"`, `"hit"`, `"sunk <name>"` or, for the last ship, `"won"`; a square twice, one outside, and a shot after the end are errors. `sea(hidden=True)` gives the rows as texts: `.` unknown, `o` miss, `x` hit, `#` sunk, and with `hidden=False` also `S` for what still floats.

A square is a text such as `B7`. A ship is a tuple of its first square, its length and its way, and ships are only read.
