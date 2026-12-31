# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from geometry.hulls import *


def test_hidden():
    assert hull([]) == [] and hull([(1, 1), (1, 1)]) == [(1, 1)] and hull([(2, 2), (0, 0), (1, 1)]) == [(0, 0), (2, 2)]
    assert hull([(0, 0), (1, 0), (2, 0), (2, 1), (2, 2), (0, 2), (0, 1)]) == [(0, 0), (2, 0), (2, 2), (0, 2)]
    assert hull([(3, 0), (0, 0), (0, 3)]) == [(0, 0), (3, 0), (0, 3)]
    assert diameter([]) == 0 and diameter([(1, 1)]) == 0 and diameter([(0, 0), (3, 4), (3, 4)]) == 5 and diameter([(0, 0), (1, 1), (3, 4), (2, 0)]) == 5
    assert diameter([(0, 0), (1, 0), (5, 0)]) == 5
    import random, time
    from math import hypot
    source = random.Random(5)
    for _ in range(200):
        some = [(source.randrange(9), source.randrange(9)) for _ in range(source.randrange(2, 12))]
        slow = max(hypot(a[0] - b[0], a[1] - b[1]) for a in some for b in some)
        assert diameter(some) == pytest.approx(slow), some
    many = [(source.gauss(0, 100), source.gauss(0, 100)) for _ in range(20000)]
    begin = time.perf_counter()
    assert diameter(many) > 500
    assert time.perf_counter() - begin < 2
    with pytest.raises(ValueError):
        smallest_box([])
    assert smallest_box(iter([(1, 1)])) == (1, 1, 1, 1)
