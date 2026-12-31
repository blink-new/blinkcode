import pytest

from matrix.sums import *


def test_sums():
    assert Sums([[1, 2], [3, 4]]).total(0, 0, 1, 1) == 10
    assert largest([[1, -2], [3, 4]]) == (7, (1, 0, 1, 1))
