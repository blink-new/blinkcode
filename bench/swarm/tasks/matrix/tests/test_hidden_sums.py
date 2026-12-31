# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from matrix.sums import *


def test_hidden():
    sums = Sums([[1, 2, 3], [4, 5, 6], [7, 8, 9]])
    assert sums.total(1, 1, 2, 2) == 28 and sums.total(0, 0, 0, 0) == 1 and sums.total(0, 2, 2, 2) == 18 and sums.total(2, 0, 2, 2) == 24
    for bad in [(-1, 0, 1, 1), (0, 0, 3, 0), (1, 0, 0, 0), (0, 2, 0, 1), (0, 0, 0, 3)]:
        with pytest.raises(IndexError):
            sums.total(*bad)
    assert largest([[-5, -2], [-3, -9]]) == (-2, (0, 1, 0, 1)) and largest([[0, 0], [0, 0]]) == (0, (0, 0, 0, 0)) and largest([[1, -1, 1]]) == (1, (0, 0, 0, 0))
    assert largest([[1, 2, -1, -4, -20], [-8, -3, 4, 2, 1], [3, 8, 10, 1, 3], [-4, -1, 1, 7, -6]]) == (29, (1, 1, 3, 3))
    assert largest([[0, 5]]) == (5, (0, 0, 0, 1)) and largest([[-1, 1, 5]]) == (6, (0, 1, 0, 2)) and largest([[2, -2, 5]]) == (5, (0, 0, 0, 2))
    import random
    source = random.Random(3)
    for _ in range(40):
        rows, columns = source.randrange(1, 5), source.randrange(1, 5)
        a = [[source.randrange(-4, 5) for _ in range(columns)] for _ in range(rows)]
        every = [(-sum(sum(row[l:r + 1]) for row in a[t:b + 1]), (t, l, b, r)) for t in range(rows) for l in range(columns) for b in range(t, rows) for r in range(l, columns)]
        assert largest(a) == (-min(every)[0], min(every)[1]), a
    import time
    begin = time.perf_counter()
    largest([[source.randrange(-9, 10) for _ in range(60)] for _ in range(60)])
    assert time.perf_counter() - begin < 10
    assert row_with_most([[1, 1], [2, 0], [-1, 9]]) == 2 and row_with_most([[1], [1]]) == 0
    for call in [lambda: Sums([]), lambda: largest([[]]), lambda: row_with_most([[1], [1, 2]])]:
        with pytest.raises(ValueError):
            call()
