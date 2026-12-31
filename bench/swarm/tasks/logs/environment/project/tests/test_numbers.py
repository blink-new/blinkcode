import pytest

from logtools.numbers import *


def test_numbers():
    assert percentile([1, 2, 3, 4], 50) == 2
    assert histogram([1, 5, 9], [0, 5]) == [0, 1, 2]
