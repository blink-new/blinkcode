# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from measures.timers import *


def test_hidden():
    for text, wanted in {
        "1 hour 30 minutes": [(5400, 5400)], "1 hour and 30 min": [(5400, 5400)], "half an hour, an hour": [(1800, 1800), (3600, 3600)], "1/2-1 h": [(1800, 3600)], "2 1/2 MINS": [(150, 150)], "1.5 hrs": [(5400, 5400)], "30 minutes and 1 hour": [(1800, 1800), (3600, 3600)],
        "Mix 3 eggs in 2 bowls": [], "": [], "10 seconds. 5 secs": [(10, 10), (5, 5)], "10–12 min": [(600, 720)], "a minute": [(60, 60)], "2 hams": [], "3 minutess": [], "1 hour, 30 minutes": [(3600, 3600), (1800, 1800)], "1 to 2 hours 10 minutes": [(4200, 7800)], "1 hour 5 minutes 10 seconds": [(3910, 3910)],
    }.items():
        assert parse_times(text) == wanted, text
    assert schedule({}, 0) == {} and schedule({"a": []}, 5) == {"a": []}
    roast = [("season", 10, True), ("roast", 100, False), ("carve", 10, True)]
    salad = [("wash", 5, True), ("cut", 10, True)]
    assert schedule({"roast": roast, "salad": salad}, 1000) == {"roast": [("season", 880, 890), ("roast", 890, 990), ("carve", 990, 1000)], "salad": [("wash", 975, 980), ("cut", 980, 990)]}
    long = schedule({"roast": roast, "salad": [("cut", 100, True)], "soup": [("cook", 50, False), ("stir", 5, True)]}, 1000)
    assert long["salad"] == [("cut", 890, 990)] and long["soup"] == [("cook", 825, 875), ("stir", 875, 880)]
    assert schedule({"a": [("x", 10, True)], "b": [("y", 10, True)], "c": [("z", 0, True)], "d": [("w", 10, False)]}, 100) == {"a": [("x", 90, 100)], "b": [("y", 80, 90)], "c": [("z", 100, 100)], "d": [("w", 90, 100)]}
    with pytest.raises(ValueError):
        schedule({"a": [("x", -1, True)]}, 5)
