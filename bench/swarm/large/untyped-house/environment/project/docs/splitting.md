# `workshop.splitting`

`split(cents, count)` divides an amount into `count` parts that differ by at most one cent and add up exactly; the larger parts come first, also for negative amounts (larger by their size). `by_weight(cents, weights)` divides in proportion: each part is first cut towards zero, then the cents that are left go one by one to the parts with the largest rest, the earlier one first when rests are equal. Weights are whole numbers, none negative, not all zero; a weight of zero never gets anything. A count below 1 or wrong weights are a `ValueError`.

Cents, counts and weights are whole numbers. Weights can be anything that can be gone through once.
