# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from geometry.circles import *


def test_hidden():
    from math import pi, sqrt
    assert overlap((0, 0, 3), (1, 0, 1)) == pytest.approx(pi) and overlap((0, 0, 1), (0, 0, 1)) == pytest.approx(pi) and overlap((0, 0, 1), (2, 0, 1)) == 0
    assert overlap((0, 0, 1), (1, 0, 1)) == pytest.approx(2 * pi / 3 - sqrt(3) / 2) and overlap((0, 0, 2), (2, 0, 1)) == overlap((2, 0, 1), (0, 0, 2))
    def near(found, wanted):
        assert len(found) == len(wanted) and all(one == pytest.approx(two, abs=1e-9) for one, two in zip(found, wanted)), found
    near(meet((0, 0, 5), (6, 0, 5)), [(3, -4), (3, 4)])
    near(meet((0, 0, 5), (0, 6, 5)), [(-4, 3), (4, 3)])
    near(meet((0, 0, 3), (1, 0, 2)), [(3, 0)])
    near(meet((0, 0, 3), (1, 0, 1)), [])
    near(meet((0, 0, 1), (0, 0, 2)), [])
    with pytest.raises(ValueError):
        meet((1, 1, 1), (1, 1, 1))
    assert around((1, 0), (0, 1), (-1, 0)) == pytest.approx((0, 0, 1)) and around((5, 5), (5, 9), (8, 5)) == pytest.approx((6.5, 7, 2.5))
    with pytest.raises(ValueError):
        around((0, 0), (1, 1), (2, 2))
    near(tangents((5, 0), (0, 0, 3)), [(1.8, -2.4), (1.8, 2.4)])
    near(tangents((1, 7), (1, 2, 3)), [(-1.4, 3.8), (3.4, 3.8)])
    near(tangents((3, 0), (0, 0, 3)), [(3, 0)])
    near(tangents((1, 0), (0, 0, 3)), [])
