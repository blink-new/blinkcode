# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from caches.frequent import *


def test_hidden():
    cache = FrequentCache(2)
    cache.put("a", 1), cache.put("b", 2)
    assert cache.put("c", 3) == "a" and cache.uses("a") == 0 and cache.get("a", 9) == 9 and cache.uses("a") == 0
    cache.put("b", 5)
    assert cache.uses("b") == 2 and cache.put("d", 4) == "c" and cache.put("e", 5) == "d" and cache.get("b") == 5 and cache.uses("b") == 3
    three = FrequentCache(3)
    for key, times in [("x", 5), ("y", 4), ("z", 1)]:
        for _ in range(times):
            three.put(key, key)
    three.get("x"), three.get("y")
    three.age()
    assert [three.uses(key) for key in "xyz"] == [3, 2, 1]
    three.age(), three.age()
    assert [three.uses(key) for key in "xyz"] == [1, 1, 1] and three.put("new", 0) == "z" and three.put("newer", 0) == "x" and three.put("newest", 0) == "y"
    mixed = FrequentCache(1)
    mixed.put(1, 1)
    assert mixed.put("one", 1) == 1 and mixed.put((1, 2), 1) == "one"
    with pytest.raises(ValueError):
        FrequentCache(0)
    import time
    big = FrequentCache(50000)
    begin = time.perf_counter()
    for n in range(150000):
        big.put(n, n)
        big.get(n // 3)
    assert time.perf_counter() - begin < 8
