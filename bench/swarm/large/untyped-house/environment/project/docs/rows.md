# `workshop.rows`

`Rows(width, height, wanted, drops=False)` is a game of rows for `X` (who begins) and `O`: tic-tac-toe is `Rows(3, 3, 3)`, connect four `Rows(7, 6, 4, drops=True)`. `play(column, row=None)` sets the sign of whoever's turn it is, both counted from 0 at the top left; with `drops` there is no row (giving one is an error), and it falls to the lowest free place. It gives `"won"`, `"draw"` (the board is full) or `None`. `turn` is `"X"`, `"O"` or `None` when it is over. `undo()` takes back the last one, also the one that ended the game; without one it is an error. `board()` gives the rows as texts with `.` for free. `winning_moves()` lists the `(column, row)` with which whoever's turn it is would win at once, sorted; a taken place, one outside, and a move after the end are errors.

Columns, rows and sizes are whole numbers, a sign and what `play` says are texts, or nothing.
