# Write the caches

`caches` has five ways to remember things. Its modules are only declared; write them. They don't use each other. Every class that takes `clock` calls it for the time in seconds and never asks the system itself. Sizes below 1 are a `ValueError`.

## `caches/recent.py`

`RecentCache(size)` keeps the `size` entries that were used last. `get(key, default=None)` and `put(key, value)` count as use, `key in cache` and `len(cache)` don't. `put` gives the `(key, value)` that had to go, or `None`; a new value for a known key drives nothing out. `items()` lists the entries, the last used first. `resize(size)` drops the oldest and gives them as a list, the oldest first. `drop(key)` tells whether it was there. Both `get` and `put` take the same time however many entries there are. `None` is a value like any other.

## `caches/timed.py`

`TimedCache(seconds, clock, size=None)` forgets entries `seconds` after they were put; an entry that is exactly that old is gone. `put(key, value, seconds=None)` can give one entry a time of its own; a new `put` starts it anew. `get(key, default=None)` doesn't make it live longer. `touch(key)` starts its time anew, with the time it was put with, and tells whether it was there. `len` counts only what is still alive. With `size`, a `put` of a new key into a full cache first removes what is dead, and only if that isn't enough the entry that would die first. `next_end()` is the time at which the next entry dies, or `None`.

## `caches/frequent.py`

`FrequentCache(size)` keeps what is used most often. `get(key, default=None)` of a known key and every `put` count as one use. When a new key is put into a full cache, the entry with the fewest uses goes, and of several the one that was used longest ago; the new one starts with one use. `put` gives the key that had to go, or `None`. `uses(key)` is the count, 0 for an unknown key. `age()` halves all counts, rounded down but never below 1, and keeps the order among those that are now equal: who was used later goes later. `get` and `put` must stay quick for 50,000 entries.

## `caches/loading.py`

`Loader(load)` calls `load(keys)` for many at once: it takes a list of keys and gives a dict of those it found. `get(key)` gives one, `get_many(keys)` a dict of the found ones in the order asked, each key once; both ask `load` only for keys that aren't known yet, in the order asked and each once, and don't call it when nothing is missing. What `load` doesn't find is remembered as missing, and `get` then raises a `KeyError`. When `load` raises, nothing is remembered. `prime(key, value)` puts one in, `forget(key)` takes one out, also a missing one. `Loader(load, batch=n)` never asks for more than `n` at once; keys of batches that came before one that fails stay known.

## `caches/remembering.py`

`remember(size=None, key=None)` is a decorator that keeps the results of a function; `size` limits it to the last used ones. Arguments count as the same when Python would bind them the same: `f(1, b=2)`, `f(a=1, b=2)` and a left-out argument with that default are one call. But `1`, `1.0` and `True` are three. Lists, dicts and sets as arguments work too, by what they hold. An exception isn't kept. `key`, a function with the same arguments, gives what to compare instead. The function gets `info()`, a dict with `hits`, `misses` and `size` (how many are kept now), `forget(*args, **kwargs)`, which drops the result of that call and tells whether there was one, and `clear()`, which drops all and sets the counts to 0. Name and docstring of the function stay. It also works without brackets, as `@remember`. For methods, each object has results of its own.

Run all tests with `python -m pytest -q`, and those of one module with, for example, `python -m pytest -q tests/test_recent.py`. The tests that are there cover only a part of what is described here, so add your own. Use only the standard library. Don't change names, arguments or the place of a file.
