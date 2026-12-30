# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from logtools.numbers import *


def test_hidden():
    values = [15, 20, 35, 40, 50]
    assert [percentile(values, p) for p in (0, 5, 30, 40, 41, 50, 100)] == [15, 15, 20, 20, 35, 35, 50]
    assert percentile(iter([9, 1]), 50) == 1 and percentile([7], 99.9) == 7 and percentile(range(1, 101), 7) == 7 and percentile(range(1, 1001), 99.9) in (999, 1000) and percentile(range(1, 101), 29) == 29
    for bad in [([], 50), ([1], 101), ([1], -1)]:
        with pytest.raises(ValueError):
            percentile(*bad)
    assert histogram(iter([-1, 0, 4, 5, 10, 11]), [0, 5, 10]) == [1, 2, 1, 2] and histogram([], [1]) == [0, 0]
    for bad in [[], [1, 1], [2, 1]]:
        with pytest.raises(ValueError):
            histogram([1], bad)
    rolling = Rolling(10)
    assert (rolling.sum(), rolling.count(), rolling.highest()) == (0, 0, None)
    for time, value in [(0, 5), (4, 9), (9, 1)]:
        rolling.add(time, value)
    assert (rolling.sum(), rolling.count(), rolling.highest()) == (15, 3, 9)
    rolling.add(10, 2)
    assert (rolling.sum(), rolling.count(), rolling.highest()) == (12, 3, 9)
    rolling.add(14, 2)
    assert (rolling.sum(), rolling.count(), rolling.highest()) == (5, 3, 2)
    with pytest.raises(ValueError):
        rolling.add(13, 1)
    assert rolling.count() == 3
    import time as clock
    begin, many = clock.perf_counter(), Rolling(50000)
    for n in range(200000):
        many.add(n, -n)
        many.highest(), many.sum()
    assert clock.perf_counter() - begin < 5 and many.count() == 50000 and many.highest() == -150000
