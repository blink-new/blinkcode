# Write the data structures

`structures` has six ways to keep things. Its modules are only declared; write them. They don't use each other. They are ES modules for Node 24, and nothing but what comes with Node may be used.

## `structures/heap.js`

`Heap(compare, items = [])` keeps the smallest item at hand: `push(item)`, `pop()` (`undefined` when empty), `peek()`, `size`, `remove(item)` (takes one such item out, compared with `===`, and tells whether there was one), `update(item)` (puts an item that was changed from outside to its right place). Of equal items the one that came first is popped first, also after `update`, which counts as coming anew only if `compare` finds the item changed against no other: an updated item keeps its age. Building one from `items` takes linear time, `push`, `pop`, `remove` and `update` logarithmic time. `update` of an item that isn't in it changes nothing. Going through a heap gives the items in order without changing it.

## `structures/trie.js`

`Trie()` keeps texts by their beginnings: `set(key, value = true)` (gives the trie, so that calls can be chained), `get(key)`, `has(key)`, `delete(key)` (tells whether it was there), `size`. `startingWith(prefix, most = Infinity)` gives `[key, value]` pairs in the order of the characters' codes, shorter keys before longer ones with the same beginning; `longestPrefix(text)` the pair with the longest key that `text` begins with, or `null`; `complete(prefix)` the longest text that all keys beginning with `prefix` have in common, `null` when there is none. The empty text is a key like any other, and `undefined` a value like any other. Deleted keys leave nothing behind. Finding what begins with a rare prefix takes no longer when there are many other keys.

## `structures/ring.js`

`Ring(size)` keeps the last `size` items: `push(...items)` gives the ones that had to go, in order; `shift()` and `pop()` take the oldest and the newest (`undefined` when empty); `unshift(item)` puts one in front only if there is room, and tells whether it did; `at(index)` counts from the oldest, negative from the newest, `undefined` outside; `length`, `isFull`, `clear()`, `toArray()`, and it can be gone through, oldest first. `resize(size)` keeps the newest and gives what had to go. All but `resize`, `clear` and `toArray` take the same time for every size, and items that are gone aren't held in memory. A size that is no whole number above 0 is a `RangeError`.

## `structures/groups.js`

`Groups(items = [])` keeps which things belong together (a union-find): `add(item)`, `join(a, b)` (adds what is unknown, tells whether two groups became one), `same(a, b)` (`false` for unknown ones, `true` for a known one and itself), `size(item)` (0 for an unknown one), `count` (how many groups), `group(item)` (the members in the order in which they were added, `[]` for an unknown one), `all()` (all groups, by their first member, members in order of being added), `undo()` takes back the last `join` that joined something and gives its two items, or `null` when there is none; items that were added stay. Any value can be an item. A million calls of `join` and `same` take less than five seconds.

## `structures/spans.js`

`Spans()` is a map from spans of numbers (`start` included, `end` not) to values: `set(start, end, value)` overwrites whatever was there before, `delete(start, end)` empties a stretch, both give the map, so that calls can be chained; `get(point)` gives the value or `undefined`, `between(start, end)` the pieces that lie in a stretch, cut to it, as `[start, end, value]` in order; going through it gives all pieces. Whoever changes a piece that was given out doesn't change the map. Pieces that touch and have the same value (`Object.is`) are always one. An `end` that isn't above `start` is a `RangeError`; infinite ends are allowed. `gaps(start, end)` gives the empty stretches as `[start, end]`. `get` takes logarithmic time.

## `structures/bits.js`

`Bits(size)` is a set of whole numbers from 0 up to `size - 1`, packed into 32 bits a piece (a `size` that is no whole number of 0 or more is a `RangeError`): `add(n)`, `delete(n)`, `toggle(n)`, `has(n)`, `count` (how many are in), `clear()`, `addRange(start, end)` (without `end`; when a part of it lies outside it is a `RangeError` and nothing is added); `add`, `delete`, `toggle` and `addRange` give the set itself, so that calls can be chained; `next(n)` (the smallest member that is at least `n`, or -1), and `union(other)`, `intersect(other)`, `without(other)`, which give new ones as large as the larger, larger and own size; `equals(other)` compares members, not sizes. Adding, deleting or toggling outside, or by a value that is no whole number, is a `RangeError`; `has` is `false` there. It can be gone through in order. `toHex()` writes the pieces, the first numbers first, as eight hex digits each; `Bits.fromHex(text, size)` reads it, and is an `Error` for a text that doesn't fit the size or has members outside.

Run all tests with `node --test`, and those of one module with, for example, `node --test tests/heap.test.js`. The tests that are there cover only a part of what is described here, so add your own. Use only the standard library. Don't change names, arguments or the place of a file.
