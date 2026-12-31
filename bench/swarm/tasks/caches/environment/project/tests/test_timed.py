import pytest

from caches.timed import *


def test_timed():
    now = [0]
    cache = TimedCache(10, lambda: now[0])
    cache.put("a", 1)
    assert cache.get("a") == 1
    now[0] = 11
    assert cache.get("a") is None
