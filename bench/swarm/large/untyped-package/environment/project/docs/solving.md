# `workshop.solving`

`solve(a, b)` solves `a * x = b` for a square matrix of whole numbers or fractions and a list `b`, and gives a list of `fractions.Fraction`; when there is no single answer it is a `ValueError`. `determinant(a)` is exact, a whole number for whole numbers. `inverse(a)` is a matrix of `Fraction`s, or a `ValueError`. `rank(a)` is the number of independent rows, for any size.

A number that is given is a whole number or a `Fraction`. What is given is a sequence, of sequences for a matrix; what comes back are lists. `solve` and `inverse` give `Fraction`s, `determinant` one of the two.
