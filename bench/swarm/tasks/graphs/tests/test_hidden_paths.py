# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from graphs.paths import *


def test_hidden():
    graph = {"a": {"b": 1, "c": 1, "d": 2, "e": 9}, "b": {"d": 1}, "c": {"d": 1}, "d": {"e": 2}, "x": {"a": 1}}
    assert shortest(graph, "a", "d") == (2, ["a", "d"]) and shortest(graph, "a", "e") == (4, ["a", "d", "e"]) and shortest(graph, "a", "x") is None and shortest(graph, "e", "e") == (0, ["e"])
    assert shortest({"a": {"c": 1, "b": 1}, "b": {"d": 1}, "c": {"d": 1}}, "a", "d") == (2, ["a", "b", "d"])
    assert shortest({"a": {"b": 0}, "b": {"a": 0, "c": 0}}, "a", "c") == (0, ["a", "b", "c"])
    assert distances(graph, "a") == {"a": 0, "b": 1, "c": 1, "d": 2, "e": 4} and steps(graph, "x") == {"x": 0, "a": 1, "b": 2, "c": 2, "d": 2, "e": 2} and distances(graph, "e") == {"e": 0}
    for call in [lambda: shortest(graph, "a", "nobody"), lambda: distances(graph, "nobody"), lambda: shortest({}, 1, 1)]:
        with pytest.raises(KeyError):
            call()
    with pytest.raises(ValueError):
        shortest({"a": {"b": 1}, "z": {"y": -1}}, "a", "b")
    grid = {(x, y): {(x + 1, y): 1, (x, y + 1): 1} for x in range(60) for y in range(60)}
    far, path = shortest(grid, (0, 0), (59, 59))
    assert far == 118 and path[:3] == [(0, 0), (0, 1), (0, 2)] and len(path) == 119
    line = {n: {n + 1: 1} for n in range(20000)}
    assert shortest(line, 0, 20000)[0] == 20000
