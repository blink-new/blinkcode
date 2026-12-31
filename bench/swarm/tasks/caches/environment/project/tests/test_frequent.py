import pytest

from caches.frequent import *


def test_frequent():
    cache = FrequentCache(2)
    cache.put("a", 1), cache.put("b", 2), cache.get("a")
    assert cache.put("c", 3) == "b"
