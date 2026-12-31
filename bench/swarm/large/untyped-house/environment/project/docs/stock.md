# `workshop.stock`

`Stock(counts)` knows how many there are of each thing. `free(sku, but=None)` gives how many nobody has set aside, not counting what the order `but` holds. `reserve(order, items)` sets aside, or raises `OutOfStock`; `release(order)` gives back; `ship(order)` takes them out for good.

An order and a thing are texts, counts whole numbers. Counts and items are only read.
