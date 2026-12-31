# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from planning.rooms import *


def test_hidden():
    assert fits([]) and fits([(5, 6), (1, 2)]) and not fits([(1, 9), (2, 3), (4, 5)])
    assert rooms({"d": (0, 9), "a": (0, 1), "b": (0, 2), "c": (2, 3), "e": (1, 4)}) == {"a": 0, "b": 1, "d": 2, "e": 0, "c": 1} and rooms({}) == {}
    assert rooms({"x": (0, 3), "y": (0, 3), "z": (3, 4)})["z"] == 0
    assert most_meetings({"long": (0, 10), "b": (1, 2), "a": (0, 2), "c": (2, 4), "d": (3, 5), "e": (4, 5)}) == ["a", "c", "e"] and most_meetings({}) == [] and most_meetings({"one": (5, 6)}) == ["one"]
    busy = {"ann": [(9, 10), (12, 13)], "bob": [(8, 9), (9, 11), (16, 20)], "cy": []}
    assert free(busy, (9, 18), 1) == [(11, 12), (13, 16)] and free(busy, (9, 18), 2) == [(13, 16)] and free({}, (0, 5), 5) == [(0, 5)] and free({}, (0, 5), 6) == [] and free(busy, (5, 7), 1) == [(5, 7)] and free({"a": [(2, 3)]}, (0, 5), 0) == [(0, 2), (3, 5)] and free({"a": [(0, 5)]}, (0, 5), 0) == []
    for call in [lambda: fits([(2, 1)]), lambda: rooms({"a": (1, 1)}), lambda: most_meetings({"a": (1, 0)}), lambda: free({"a": [(3, 2)]}, (0, 5), 1), lambda: free({}, (5, 5), 1)]:
        with pytest.raises(ValueError):
            call()
