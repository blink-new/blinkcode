# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from station.winds import *


def test_hidden():
    assert mean_direction([(1, 350), (1, 10)]) == 0 and mean_direction([(2, 340), (2, 0)]) == 350 and mean_direction([(0, 0), (3, 180)]) == 180 and mean_direction([(3, 0), (4, 90)]) == 53.1 and mean_direction([(1, 359.99)]) == 0
    assert mean_direction([(1, 0), (1, 180)]) is None and mean_direction([]) is None and mean_direction([(0, 50)]) is None and mean_direction(iter([(5, 225)])) == 225
    assert [name(angle) for angle in (0, 11.24, 11.25, 33.75, 348.74, 348.75, 359.9, 360, 720, -1, -90, 180, 191.25)] == ["N", "N", "NNE", "NE", "NNW", "N", "N", "N", "N", "N", "W", "S", "SSW"]
    assert gust([(3, 0), (6, 0), (9, 0), (0, 0)]) == 6 and gust([(3, 0), (6, 0)]) == 4.5 and gust([]) is None and gust(iter([(7, 1)])) == 7 and gust([(9, 0), (0, 0), (0, 0), (3, 0), (3, 0), (6, 0)]) == 4
