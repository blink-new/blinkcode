# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from planning.spans import *


def test_hidden():
    assert union([(5, 6), (1, 2), (2, 3)]) == [(1, 3), (5, 6)] and union([]) == [] and union([(1, 9), (2, 3)]) == [(1, 9)]
    assert subtract([(0, 5), (5, 10), (20, 30)], [(-5, 1), (4, 6), (9, 25), (29, 99)]) == [(1, 4), (6, 9), (25, 29)] and subtract([(1, 2)], []) == [(1, 2)] and subtract([], [(1, 2)]) == [] and subtract([(1, 2)], [(0, 5)]) == [] and subtract([(1, 5)], [(7, 9)]) == [(1, 5)] and subtract([(5, 9)], [(1, 2)]) == [(5, 9)]
    assert intersect([(0, 5), (7, 9)], [(3, 8)]) == [(3, 5), (7, 8)] and intersect([(0, 5)], [(5, 6)]) == [] and intersect([(0, 9)], [(1, 2), (2, 3)]) == [(1, 3)]
    assert covered([(0, 5), (3, 8), (10, 11)]) == 9 and covered([]) == 0
    assert busiest([(0, 5), (3, 8), (4, 6)]) == (3, 4, 5) and busiest([(0, 2), (2, 4)]) == (1, 0, 4) and busiest([]) == (0, None, None) and busiest([(0, 9), (1, 3), (3, 5), (6, 7)]) == (2, 1, 5) and busiest([(0, 1), (5, 6)]) == (1, 0, 1)
    for call in [union, covered, busiest, lambda spans: subtract([(0, 1)], spans), lambda spans: intersect(spans, [])]:
        with pytest.raises(ValueError):
            call([(3, 3)])
    import time
    many = [(n * 7 % 50021, n * 7 % 50021 + n % 13 + 1) for n in range(50000)]
    begin = time.perf_counter()
    union(many), subtract(many, many[::3]), intersect(many, many[::2]), busiest(many)
    assert time.perf_counter() - begin < 5
