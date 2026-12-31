# Write the rules of six games

`games` knows the rules of six games. Its modules are only declared; write them. They don't use each other. What isn't allowed is a `ValueError`, and changes nothing.

## `games/poker.py`

Cards are texts such as `AS`, `TD`, `9H`, `2C` (ranks `23456789TJQKA`, suits `CDHS`). `name(hand)` of five cards is `"straight flush"`, `"four of a kind"`, `"full house"`, `"flush"`, `"straight"`, `"three of a kind"`, `"two pairs"`, `"pair"` or `"high card"`; the ace may also be the lowest card of a straight. `best(cards)` gives the best five of five to seven cards as a list, in the order they were given. `winners(hands)` takes a dict from person to cards (five to seven) and gives the sorted names of those with the best hand; suits never decide. Unknown cards, the same card twice (also in two hands) and wrong numbers are errors.

## `games/bowling.py`

`Bowling()` counts one person's game: `roll(pins)`; `frames()` lists the sums after each frame that can be counted already; `score()` is the last of them, or 0; `is_over`; `frame` is the number of the frame that the next ball belongs to (1 to 10, `None` when it is over). A strike counts the next two balls, a spare the next one; the tenth frame has a third ball after a strike or a spare. More pins than stand, fewer than 0, what is no whole number, and a ball after the end are errors. `best_possible()` is the highest score that can still be reached.

## `games/fleet.py`

`Fleet(size, ships)` is one side of a game of battleships on `size` x `size` squares named like `B7` (letters for columns from `A`, numbers for rows from 1; size at most 26). `ships` is a dict from name to `(first square, length, "right" | "down")`. Ships that leave the board, or touch another one, also at a corner, are an error. `shoot(square)` gives `"miss"`, `"hit"`, `"sunk <name>"` or, for the last ship, `"won"`; a square twice, one outside, and a shot after the end are errors. `sea(hidden=True)` gives the rows as texts: `.` unknown, `o` miss, `x` hit, `#` sunk, and with `hidden=False` also `S` for what still floats.

## `games/rows.py`

`Rows(width, height, wanted, drops=False)` is a game of rows for `X` (who begins) and `O`: tic-tac-toe is `Rows(3, 3, 3)`, connect four `Rows(7, 6, 4, drops=True)`. `play(column, row=None)` sets the sign of whoever's turn it is, both counted from 0 at the top left; with `drops` there is no row (giving one is an error), and it falls to the lowest free place. It gives `"won"`, `"draw"` (the board is full) or `None`. `turn` is `"X"`, `"O"` or `None` when it is over. `undo()` takes back the last one, also the one that ended the game; without one it is an error. `board()` gives the rows as texts with `.` for free. `winning_moves()` lists the `(column, row)` with which whoever's turn it is would win at once, sorted; a taken place, one outside, and a move after the end are errors.

## `games/words.py`

`Board(words)` is a game with letters on an endless board; `words` are the allowed ones, in any case. `play(word, x, y, way)` lays a word from the square `(x, y)` to the `"right"` or `"down"` and gives its points: the first word may lie anywhere; each later one must use at least one letter that lies there and must lay at least one new one; letters that lie there must fit; every row of two or more letters that arises, along and across, must be an allowed word, the laid one as a whole row. Points: the values of the English Scrabble (`_` isn't used) of all letters of all words that are new or longer now, also of the letters that lay there; seven new letters or more at once give 50 more. `rows()` gives the smallest rectangle around all letters as texts, `.` for free, `[]` for an empty board.

## `games/codes.py`

`judge(secret, guess)` of Mastermind gives `(right, near)`: letters at the right place, and letters that are in the secret at another place, each letter of the secret counted once; different lengths are an error. `possible(colors, length, guesses)` lists all codes, sorted, that fit every `(guess, (right, near))` so far; `colors` is a text of different letters, and each may come several times. `next_guess(colors, length, guesses)` gives the first of the possible codes whose answer leaves the fewest codes in the worst case (looked at over all possible codes, and choosing only among them); when none fits, it is an error. For 6 colors and 4 places after one guess it takes less than ten seconds. `play(colors, secret)` lets it guess, beginning with the first half of the places in the first color and the rest in the second (`AABB`; with an odd length the second gets the extra place, with one color all in it), and gives the list of guesses up to the secret.

Run all tests with `python -m pytest -q`, and those of one module with, for example, `python -m pytest -q tests/test_poker.py`. The tests that are there cover only a part of what is described here, so add your own. Use only the standard library. Don't change names, arguments or the place of a file.
