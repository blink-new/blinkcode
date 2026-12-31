# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from graphs.matching import *


def test_hidden():
    def right(likes, count):
        found = pair(likes)
        assert len(found) == count and len(set(found.values())) == count and all(thing in likes[person] for person, thing in found.items()), found
    right({}, 0), right({"a": []}, 0), right({"a": [1, 2], "b": [1], "c": [2, 3], "d": [3, 4]}, 4), right({"a": [1], "b": [1], "c": [1, 2]}, 2)
    right({n: [n, n + 1] for n in range(40)} | {99: [0]}, 41)
    right({"p": ["x", "x"], "q": ["x"]}, 1)
    assert two_sides([(1, 2), (2, 3), (9, 8)]) == ([1, 3, 8], [2, 9]) and two_sides([(1, 2), (2, 3), (3, 1)]) is None and two_sides([]) == ([], []) and two_sides([(1, 1)]) is None and two_sides([(1, 2), (2, 1), (2, 3), (3, 4), (4, 1)]) == ([1, 3], [2, 4])
    assert flow([("s", "a", 10), ("s", "b", 10), ("a", "b", 2), ("a", "t", 4), ("a", "c", 8), ("b", "c", 9), ("c", "t", 10)], "s", "t") == 14
    assert flow([("s", "a", 1), ("s", "b", 1), ("a", "b", 1), ("a", "t", 1), ("b", "t", 1)], "s", "t") == 2 and flow([("s", "t", 2), ("s", "t", 3)], "s", "t") == 5 and flow([("t", "s", 5)], "s", "t") == 0 and flow([], "s", "t") == 0
    assert flow([("s", "a", 10**9), ("s", "b", 10**9), ("a", "b", 1), ("a", "t", 10**9), ("b", "t", 10**9)], "s", "t") == 2 * 10**9
    with pytest.raises(ValueError):
        flow([], "s", "s")
