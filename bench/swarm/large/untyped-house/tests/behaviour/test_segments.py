import pytest

from workshop.segments import *


def test_segments():
    assert distance_to((0, 5), (-1, 0), (1, 0)) == 5 and distance_to((4, 4), (0, 0), (1, 0)) == 5 and distance_to((3, 4), (0, 0), (0, 0)) == 5
    assert distance_to((0, 0), (0, 2), (2, 0)) == pytest.approx(2**0.5)
    assert crossing((0, 0), (1, 0), (1, 0), (1, 5)) == (1, 0) and crossing((0, 0), (1, 1), (2, 0), (3, -1)) is None
    assert crossing((0, 0), (1, 0), (0, 1), (1, 1)) is None and crossing((0, 0), (4, 0), (1, 0), (2, 0)) is None
    assert crossing((0, 0), (1, 0), (1, 0), (3, 0)) == (1, 0) and crossing((0, 0), (0, 2), (0, 5), (0, 2)) == (0, 2)
    assert crossing((0, 0), (1, 0), (2, 0), (3, 0)) is None and crossing((0, 0), (4, 0), (2, 0), (2, 3)) == (2, 0)
    assert crossing((1, 1), (1, 1), (0, 0), (2, 2)) == (1, 1) and crossing((1, 2), (1, 2), (0, 0), (2, 2)) is None
    assert crossing((0, 0), (3, 1), (0, 1), (3, 0)) == pytest.approx((1.5, 0.5))
