import pytest

from geometry.hulls import *


def test_hulls():
    assert hull([(0, 0), (2, 0), (1, 1), (2, 2), (0, 2)]) == [(0, 0), (2, 0), (2, 2), (0, 2)]
    assert smallest_box([(1, 5), (3, 2)]) == (1, 2, 3, 5)
