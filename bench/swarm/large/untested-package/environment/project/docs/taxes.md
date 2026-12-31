# `everyday.taxes`

`income_tax(cents, brackets)`: brackets are `(from_cents, percent)` pairs in any order; each percent holds for the part of the income between its start and the next one; below the lowest start nothing is due. Percents are ints or texts such as `"12.5"`. The sum is rounded half up to a cent, once at the end. Two brackets with one start, and a negative income, are a `ValueError`. `sales_tax(lines, percent, included=False)` takes amounts of single lines and gives `(net, tax, gross)` of the whole: the tax is worked out for the sum and rounded half up (by its size, for negative sums as well); with `included` the amounts already hold it. `per_line(lines, percent)` gives the tax of each line so that they add up to the tax of the sum: each is cut towards zero, and the cents left go to the lines with the largest cut-off rest, the earlier first. Lines there are not negative.

It counts in whole cents and never in floats, unless it is said.
