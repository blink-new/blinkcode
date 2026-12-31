# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from geometry.segments import *


def test_hidden():
    assert distance_to((0, 5), (-1, 0), (1, 0)) == 5 and distance_to((4, 4), (0, 0), (1, 0)) == 5 and distance_to((3, 4), (0, 0), (0, 0)) == 5
    assert distance_to((0, 0), (0, 2), (2, 0)) == pytest.approx(2**0.5)
    assert crossing((0, 0), (1, 0), (1, 0), (1, 5)) == (1, 0) and crossing((0, 0), (1, 1), (2, 0), (3, -1)) is None
    assert crossing((0, 0), (1, 0), (0, 1), (1, 1)) is None and crossing((0, 0), (4, 0), (1, 0), (2, 0)) is None
    assert crossing((0, 0), (1, 0), (1, 0), (3, 0)) == (1, 0) and crossing((0, 0), (0, 2), (0, 5), (0, 2)) == (0, 2)
    assert crossing((0, 0), (1, 0), (2, 0), (3, 0)) is None and crossing((0, 0), (4, 0), (2, 0), (2, 3)) == (2, 0)
    assert crossing((1, 1), (1, 1), (0, 0), (2, 2)) == (1, 1) and crossing((1, 2), (1, 2), (0, 0), (2, 2)) is None
    assert crossing((0, 0), (3, 1), (0, 1), (3, 0)) == pytest.approx((1.5, 0.5))
