# `everyday.splitting`

`split(cents, count)` divides an amount into `count` parts that differ by at most one cent and add up exactly; the larger parts come first, also for negative amounts (larger by their size). `by_weight(cents, weights)` divides in proportion: each part is first cut towards zero, then the cents that are left go one by one to the parts with the largest rest, the earlier one first when rests are equal. Weights are whole numbers, none negative, not all zero; a weight of zero never gets anything. A count below 1 or wrong weights are a `ValueError`.

It counts in whole cents and never in floats, unless it is said.
