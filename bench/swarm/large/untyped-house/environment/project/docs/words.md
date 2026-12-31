# `workshop.words`

`Board(words)` is a game with letters on an endless board; `words` are the allowed ones, in any case. `play(word, x, y, way)` lays a word from the square `(x, y)` to the `"right"` or `"down"` and gives its points: the first word may lie anywhere; each later one must use at least one letter that lies there and must lay at least one new one; letters that lie there must fit; every row of two or more letters that arises, along and across, must be an allowed word, the laid one as a whole row. Points: the values of the English Scrabble (`_` isn't used) of all letters of all words that are new or longer now, also of the letters that lay there; seven new letters or more at once give 50 more. `rows()` gives the smallest rectangle around all letters as texts, `.` for free, `[]` for an empty board.

A word and `way` are texts, places and points whole numbers. The words of the game can be anything that can be gone through once.
