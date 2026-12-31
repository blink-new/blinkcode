# `workshop.sums`

`Sums(a)` answers questions about parts of a matrix of numbers quickly: `total(top, left, bottom, right)` is the sum of a rectangle with both corners included, in the same time for every size; corners outside or in the wrong order are an `IndexError`. `largest(a)` gives `(sum, (top, left, bottom, right))` of the rectangle with the largest sum, at least one number; of several the smallest tuple of corners. `row_with_most(a)` is the index of the row with the largest sum, the first of several. For `largest` 60 x 60 takes less than ten seconds.

The numbers are floats, places in the matrix whole numbers. A matrix is a sequence of sequences.
