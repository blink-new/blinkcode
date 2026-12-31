import pytest

from station.smoothing import *


def test_smoothing():
    assert median([1, 2, 3])[1] == 2 and every([1, 3, 5, 7], 2) == [2, 6]
