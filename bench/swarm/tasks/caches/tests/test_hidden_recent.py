# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from caches.recent import *


def test_hidden():
    cache = RecentCache(2)
    assert cache.put("a", 1) is None and cache.put("b", 2) is None
    assert cache.get("a") == 1 and cache.put("c", 3) == ("b", 2)
    assert "a" in cache and cache.put("d", 4) == ("a", 1), "asking whether it is there is no use"
    assert cache.put("c", None) is None and len(cache) == 2 and cache.get("c", 5) is None and cache.get("zz", 5) == 5
    assert cache.items() == [("c", None), ("d", 4)]
    cache.resize(4)
    cache.put("e", 5), cache.put("f", 6), cache.get("d")
    assert cache.resize(2) == [("c", None), ("e", 5)] and cache.items() == [("d", 4), ("f", 6)] and cache.resize(9) == []
    assert cache.drop("f") and not cache.drop("f") and len(cache) == 1
    for call in [lambda: RecentCache(0), lambda: cache.resize(0)]:
        with pytest.raises(ValueError):
            call()
    import time
    big = RecentCache(100000)
    begin = time.perf_counter()
    for n in range(200000):
        big.put(n, n)
        big.get(n // 2)
    assert time.perf_counter() - begin < 5
