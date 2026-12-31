#!/bin/sh
# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
cat > /app/caches/recent.py <<'END_OF_FILE'
from collections import OrderedDict


def _checked(size):
    if size < 1:
        raise ValueError("size must be at least 1")
    return size


class RecentCache:
    def __init__(self, size):
        self._size, self._entries = _checked(size), OrderedDict()

    def __len__(self):
        return len(self._entries)

    def __contains__(self, key):
        return key in self._entries

    def get(self, key, default=None):
        if key not in self._entries:
            return default
        self._entries.move_to_end(key)
        return self._entries[key]

    def put(self, key, value):
        self._entries[key] = value
        self._entries.move_to_end(key)
        return self._entries.popitem(last=False) if len(self._entries) > self._size else None

    def items(self):
        return list(reversed(self._entries.items()))

    def resize(self, size):
        self._size = _checked(size)
        return [self._entries.popitem(last=False) for _ in range(len(self._entries) - size)]

    def drop(self, key):
        there = key in self._entries
        self._entries.pop(key, None)
        return there
END_OF_FILE
cat > /app/caches/timed.py <<'END_OF_FILE'
class TimedCache:
    def __init__(self, seconds, clock, size=None):
        if size is not None and size < 1:
            raise ValueError("size must be at least 1")
        self._seconds, self._clock, self._size = seconds, clock, size
        self._entries = {}

    def _clean(self):
        now = self._clock()
        self._entries = {key: entry for key, entry in self._entries.items() if entry[1] > now}
        return now

    def __len__(self):
        self._clean()
        return len(self._entries)

    def get(self, key, default=None):
        entry = self._entries.get(key)
        return default if entry is None or entry[1] <= self._clock() else entry[0]

    def put(self, key, value, seconds=None):
        seconds = self._seconds if seconds is None else seconds
        now = self._clock()
        if self._size and key not in self._entries and len(self._entries) >= self._size:
            self._clean()
            if len(self._entries) >= self._size:
                del self._entries[min(self._entries, key=lambda known: self._entries[known][1])]
        self._entries[key] = (value, now + seconds, seconds)

    def touch(self, key):
        now, entry = self._clock(), self._entries.get(key)
        if entry is None or entry[1] <= now:
            return False
        self._entries[key] = (entry[0], now + entry[2], entry[2])
        return True

    def next_end(self):
        self._clean()
        return min((entry[1] for entry in self._entries.values()), default=None)
END_OF_FILE
cat > /app/caches/frequent.py <<'END_OF_FILE'
import heapq


class FrequentCache:
    def __init__(self, size):
        if size < 1:
            raise ValueError("size must be at least 1")
        self._size, self._now = size, 0
        self._entries, self._heap = {}, []

    def _use(self, key, value, count):
        self._now += 1
        self._entries[key] = (value, count, self._now)
        heapq.heappush(self._heap, (count, self._now, key))
        # Old notes are skipped when they come up, and thrown away before they fill the memory.
        if len(self._heap) > 4 * self._size + 16:
            self._rebuild()

    def _rebuild(self):
        self._heap = [(count, when, key) for key, (_, count, when) in self._entries.items()]
        heapq.heapify(self._heap)

    def get(self, key, default=None):
        if key not in self._entries:
            return default
        value, count, _ = self._entries[key]
        self._use(key, value, count + 1)
        return value

    def put(self, key, value):
        gone = None
        if key not in self._entries and len(self._entries) >= self._size:
            while gone is None:
                count, when, known = heapq.heappop(self._heap)
                if known in self._entries and self._entries[known][1:] == (count, when):
                    gone = (known,)
            del self._entries[gone[0]]
        self._use(key, value, self.uses(key) + 1)
        return gone[0] if gone else None

    def uses(self, key):
        return self._entries[key][1] if key in self._entries else 0

    def age(self):
        self._entries = {
            key: (value, max(1, count // 2), when) for key, (value, count, when) in self._entries.items()
        }
        self._rebuild()
END_OF_FILE
cat > /app/caches/loading.py <<'END_OF_FILE'
_MISSING = object()


class Loader:
    def __init__(self, load, batch=None):
        if batch is not None and batch < 1:
            raise ValueError("batch must be at least 1")
        self._load, self._batch, self._known = load, batch, {}

    def get(self, key):
        return self.get_many([key])[key]

    def get_many(self, keys):
        keys = list(dict.fromkeys(keys))
        wanted = [key for key in keys if key not in self._known]
        size = self._batch or len(wanted) or 1
        for at in range(0, len(wanted), size):
            some = wanted[at:at + size]
            found = self._load(list(some))
            self._known.update({key: found.get(key, _MISSING) for key in some})
        return {key: self._known[key] for key in keys if self._known[key] is not _MISSING}

    def prime(self, key, value):
        self._known[key] = value

    def forget(self, key):
        self._known.pop(key, None)
END_OF_FILE
cat > /app/caches/remembering.py <<'END_OF_FILE'
import functools
import inspect
from collections import OrderedDict


def _frozen(value):
    if isinstance(value, dict):
        inner = frozenset((_frozen(key), _frozen(item)) for key, item in value.items())
    elif isinstance(value, (set, frozenset)):
        inner = frozenset(map(_frozen, value))
    elif isinstance(value, (list, tuple)):
        inner = tuple(map(_frozen, value))
    else:
        inner = value
    return type(value), inner


def remember(function=None, *, size=None, key=None):
    if function is None:
        return lambda function: remember(function, size=size, key=key)
    if size is not None and size < 1:
        raise ValueError("size must be at least 1")
    signature = inspect.signature(function)
    kept, counts = OrderedDict(), {"hits": 0, "misses": 0}

    def name(args, kwargs):
        if key is not None:
            return _frozen(key(*args, **kwargs))
        bound = signature.bind(*args, **kwargs)
        bound.apply_defaults()
        return tuple((name, _frozen(value)) for name, value in bound.arguments.items())

    @functools.wraps(function)
    def call(*args, **kwargs):
        known = name(args, kwargs)
        if known in kept:
            counts["hits"] += 1
            kept.move_to_end(known)
            return kept[known]
        counts["misses"] += 1
        result = function(*args, **kwargs)
        kept[known] = result
        if size is not None and len(kept) > size:
            kept.popitem(last=False)
        return result

    def forget(*args, **kwargs):
        known = name(args, kwargs)
        there = known in kept
        kept.pop(known, None)
        return there

    def clear():
        kept.clear()
        counts.update(hits=0, misses=0)

    call.info = lambda: {**counts, "size": len(kept)}
    call.forget, call.clear = forget, clear
    return call
END_OF_FILE
