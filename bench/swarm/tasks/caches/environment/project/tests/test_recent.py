import pytest

from caches.recent import *


def test_recent():
    cache = RecentCache(2)
    cache.put("a", 1)
    assert cache.get("a") == 1 and cache.get("b") is None
