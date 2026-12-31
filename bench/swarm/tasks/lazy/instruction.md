# Write the lazy sequences

`lazy` works with iterables of any kind, also endless ones. Its five modules are only declared; write them. They don't use each other. Unless something else is said, functions are generators that read no further than they must, and close what they read from when they are left early (its `return` is called). They are ES modules for Node 24, and nothing but what comes with Node may be used.

## `lazy/cutting.js`

`take(items, count)` (doesn't read the item after the last one it gives), `drop(items, count)`, `takeWhile(items, test)`, `dropWhile(items, test)`, `chunk(items, size)` gives arrays, the last may be shorter, `slide(items, size)` gives arrays of `size` items in a row, each beginning one further, none when there are fewer. `test` gets the item and its index. A size below 1 is a `RangeError` at the first `next()`.

## `lazy/joining.js`

`zip(...many)` gives arrays with one item of each and ends with the shortest, `zipLongest(filler, ...many)` with the longest. `interleave(...many)` gives one item of each in turn and leaves out those that have ended. `product(...many)` gives every combination as arrays, the last one changing fastest; it reads each input once, all but the first into memory; without inputs it gives one empty array. `merge(compare, ...many)` puts sorted inputs together, sorted; of equal items that of the earlier input comes first, and it holds only one item of each. When `zip` ends or is left early, all inputs are closed.

## `lazy/grouping.js`

`groupRuns(items, key = (item) => item)` gives `[key, items]` for each row of items with equal keys (`Object.is`), as arrays. `unique(items, key)` gives each item whose key wasn't seen before (as a `Set` compares). `partition(items, test)` gives two arrays, those that pass and the others. `countBy(items, key)` is a `Map` from key to count, `indexBy(items, key)` one from key to the last item, both in the order in which the keys came. `top(items, count, compare)` gives the largest `count` items by `compare`, largest first, equal ones as they came, and never keeps more than `count + 1` in memory. The last four aren't generators.

## `lazy/sharing.js`

`tee(items, count = 2)` gives an array of `count` iterators that each give all items; every item is read once, when the first of them needs it, and forgotten as soon as the last has had it. The source is closed when all of them were left. `peekable(items)` gives an iterator with `peek()` (the next `{ value, done }` without using it up) and `push(value)` (puts one back in front; the last pushed comes first). `replay(items)` is an iterable that can be gone through as often as one likes, also at the same time, while the source is read only once and only as far as somebody got.

## `lazy/making.js`

`range(start, end, step = 1)` gives numbers without `end`; with one argument it begins at 0; the step may be negative, a step of 0 is a `RangeError` at once; numbers are worked out as `start + n * step`, so nothing adds up wrongly. It gives an object that can be gone through again and has `length`, `includes(value)` and `at(index)` (negative from the end, `undefined` outside), none of which goes through the numbers. `iterate(seed, next)` gives `seed`, `next(seed)` and so on without end. `cycle(items)` repeats what it read, reading the source once, and ends for an empty one. `permutations(items)` gives all orders as arrays, in the order of the positions (`abc`, `acb`, `bac` …). `subsets(items)` gives all choices as arrays, smaller ones first, then by position.

Run all tests with `node --test`, and those of one module with, for example, `node --test tests/cutting.test.js`. The tests that are there cover only a part of what is described here, so add your own. Use only the standard library. Don't change names, arguments or the place of a file.
