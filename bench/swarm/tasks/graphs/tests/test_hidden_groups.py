# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from graphs.groups import *


def test_hidden():
    assert components([], [3, 1]) == [[1], [3]] and components([]) == [] and components([(2, 1), (9, 8), (5, 5)], [1, 7]) == [[1, 2], [8, 9], [5], [7]]
    assert strong({1: [2], 2: [3], 3: [1, 4], 4: [5], 5: [4], 6: [6, 1]}) == [[1, 2, 3], [4, 5], [6]] and strong({}) == [] and strong({"a": ["b"]}) == [["a"], ["b"]]
    assert strong({0: [1], 1: [2, 3], 2: [0], 3: [4], 4: [5], 5: [3], 6: [5]}) == [[0, 1, 2], [3, 4, 5], [6]]
    assert bridges([(2, 1), (1, 2), (2, 3), (3, 3)]) == [(2, 3)] and bridges([]) == [] and bridges([(4, 3), (2, 1)]) == [(1, 2), (3, 4)]
    assert bridges([(1, 2), (2, 3), (3, 1), (3, 4), (4, 5), (5, 6), (6, 4), (7, 6)]) == [(3, 4), (6, 7)]
    size = 20000
    line = [(n, n + 1) for n in range(size)]
    assert len(components(line)) == 1 and len(bridges(line)) == size and len(strong({n: [n + 1] for n in range(size)})) == size + 1 and bridges(line + [(size, 0)]) == []
