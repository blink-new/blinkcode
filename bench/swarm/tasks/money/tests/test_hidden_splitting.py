# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from money.splitting import *


def test_hidden():
    assert split(-100, 3) == [-34, -33, -33] and split(2, 4) == [1, 1, 0, 0] and split(0, 2) == [0, 0] and split(7, 1) == [7]
    assert by_weight(100, [3, 3, 1]) == [43, 43, 14] and by_weight(5, [1, 0, 1]) == [3, 0, 2] and by_weight(-5, [1, 0, 1]) == [-3, 0, -2]
    assert by_weight(10, [1, 2, 3]) == [2, 3, 5] and by_weight(1, [1, 2, 3]) == [0, 0, 1] and by_weight(10**20 + 1, [1, 1]) == [5 * 10**19 + 1, 5 * 10**19]
    assert by_weight(1000, (weight for weight in [1, 1, 1])) == [334, 333, 333]
    for bad in [[], [0, 0], [1, -1], [3, -1]]:
        with pytest.raises(ValueError):
            by_weight(10, bad)
    with pytest.raises(ValueError):
        split(10, 0)
