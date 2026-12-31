# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from caches.timed import *


def test_hidden():
    now = [100]
    cache = TimedCache(10, lambda: now[0], size=2)
    cache.put("a", 1), cache.put("b", 2, seconds=3)
    now[0] = 103
    assert cache.get("b", "gone") == "gone" and cache.get("a") == 1 and len(cache) == 1 and cache.next_end() == 110
    now[0] = 109
    assert cache.get("a") == 1
    now[0] = 110
    assert cache.get("a") is None and len(cache) == 0 and cache.next_end() is None and not cache.touch("a")
    cache.put("a", 1), cache.put("b", 2, seconds=50)
    now[0] = 115
    assert cache.touch("a") and cache.touch("b") and not cache.touch("x")
    now[0] = 124
    assert cache.get("a") == 1
    cache.put("c", 3)
    assert cache.get("a") is None and cache.get("b") == 2 and cache.get("c") == 3, "a would have died first"
    now[0] = 134
    cache.put("d", 4)
    assert cache.get("b") == 2 and cache.get("d") == 4 and cache.next_end() == 144
    now[0] = 164
    assert cache.get("b", 0) == 2
    now[0] = 165
    assert cache.get("b", 0) == 0
    cache.put("n", None)
    assert cache.get("n", 7) is None
    cache.put("n", 1, seconds=1)
    cache.put("n", 2)
    now[0] = 170
    assert cache.get("n") == 2
    with pytest.raises(ValueError):
        TimedCache(1, lambda: 0, size=0)
