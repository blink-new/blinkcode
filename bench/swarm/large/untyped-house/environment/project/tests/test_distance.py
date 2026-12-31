import pytest

from workshop.distance import *


def test_distance():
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
