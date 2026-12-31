import pytest

from geometry.circles import *


def test_circles():
    assert overlap((0, 0, 1), (5, 0, 1)) == 0
    assert meet((0, 0, 1), (2, 0, 1)) == [pytest.approx((1, 0))]
