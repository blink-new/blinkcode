# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from logtools.visits import *


def test_hidden():
    events = [("bob", 5000, "x"), ("ann", 1800, "b"), ("ann", 0, "a"), ("bob", 0, "a"), ("ann", 3601, "c"), ("bob", 5000, "a"), ("bob", 5000, "y")]
    found = visits(iter(events))
    assert [(v["user"], v["start"], v["end"], v["pages"]) for v in found] == [("ann", 0, 1800, ["a", "b"]), ("bob", 0, 0, ["a"]), ("ann", 3601, 3601, ["c"]), ("bob", 5000, 5000, ["x", "a", "y"])]
    assert len(visits(events, gap=1801)) == 3 and visits([]) == []
    assert funnel(found, ["a", "b", "c"]) == [3, 1, 0] and funnel(found, ["x", "y"]) == [1, 1] and funnel(found, []) == [] and funnel([], ["a"]) == [0]
    assert funnel([{"pages": ["b", "a", "z", "a", "b"]}], ["a", "a", "b"]) == [1, 1, 1] and funnel([{"pages": ["a"]}], ["a", "a"]) == [1, 0]
    assert returning(found) == 1.0 and returning(found[:3]) == 0.5 and returning([]) == 0.0
