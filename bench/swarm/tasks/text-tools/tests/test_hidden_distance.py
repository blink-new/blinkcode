# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from texttools.distance import *


def test_hidden():
    assert distance("", "abc") == 3 and distance("abc", "") == 3 and distance("", "") == 0
    assert distance("ab", "ba") == 1
    assert distance("ca", "abc") == 3
    assert distance("teh", "the") == 1
    assert distance("a cat", "an abct") == 4
    assert closest("STATSU", ["stash", "status", "start"]) == ["status", "stash"]
    assert closest("ab", ["abc", "ab", "b", "abcd", "xyzzy"]) == ["ab", "abc", "b", "abcd"]
    assert closest("ab", ["cd"], most=1) == []
    import time
    begin = time.perf_counter()
    closest("configuration", [f"configurat{n}" for n in range(5000)])
    assert time.perf_counter() - begin < 5
