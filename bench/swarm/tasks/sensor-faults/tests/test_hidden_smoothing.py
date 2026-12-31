# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from station.smoothing import *


def test_hidden():
    assert median([1, 9, 2, 3, 8]) == [5, 2, 3, 3, 5.5] and median([4]) == [4] and median([]) == [] and median([1, None, 5, 7]) == [1, None, 6, 6] and median([5, 1, 9, 2, 7], 5) == [5, 3.5, 5, 4.5, 7] and median([3, 1], 1) == [3, 1]
    for bad in (0, 2, -1):
        with pytest.raises(ValueError):
            median([1], bad)
    assert without_spikes([10, 999, 12, 11], 50) == [10, 11, 12, 11] and without_spikes([10, -99, 12], 50) == [10, 11, 12] and without_spikes([10, 60, 10], 50) == [10, 60, 10] and without_spikes([0, 100, 200], 50) == [0, 100, 200] and without_spikes([999, 1, 999], 50) == [999, 999, 999] and without_spikes([0, 100, 0, 100, 0], 50) == [0, 0, 100, 0, 0]
    assert without_spikes([0, None, 100, 0], 5) == [0, None, 100, 0] and without_spikes([], 1) == [] and without_spikes([5], 1) == [5]
    assert every([1, 3, 5, 7, 9], 2) == [2, 6, 9] and every([None, 4, None, None], 2) == [4, None] and every([], 3) == [] and every([0, 0], 2) == [0]
    with pytest.raises(ValueError):
        every([1], 0)
    kept = [10, 999, 12]
    without_spikes(kept, 5)
    assert kept == [10, 999, 12]
