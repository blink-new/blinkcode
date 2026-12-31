# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from geometry.polygons import *


def test_hidden():
    ell = [(0, 0), (4, 0), (4, 1), (1, 1), (1, 4), (0, 4)]
    assert area(ell) == area(ell[::-1]) == 7 and perimeter(ell) == 16
    assert centroid([(0, 0), (3, 0), (0, 3)]) == pytest.approx((1, 1)) and centroid([(0, 0), (0, 3), (3, 0)]) == pytest.approx((1, 1))
    assert centroid([(10, 10), (12, 10), (12, 12), (10, 12)]) == pytest.approx((11, 11)) and centroid([(0, 0), (1, 1), (5, 5)]) == pytest.approx((2, 2))
    assert contains(ell, (0.5, 3)) and not contains(ell, (2, 2)) and contains(ell, (1, 2)) and contains(ell, (0, 0)) and not contains(ell, (-1, 1)) and not contains(ell, (5, 0)) and contains(ell, (3, 0.5))
    diamond = [(0, -1), (1, 0), (0, 1), (-1, 0)]
    assert contains(diamond, (0, 0)) and contains(diamond, (0.5, 0.5)) and not contains(diamond, (0.6, 0.6)) and not contains(diamond, (-2, 0))
    assert is_convex(diamond) and is_convex(diamond[::-1]) and not is_convex(ell) and is_convex([(0, 0), (1, 0), (2, 0), (2, 2)])
    assert not is_convex([(0, 0), (2, 2), (2, 0), (0, 2)]) and not is_convex([(0, 0), (1, 1), (2, 2)])
    star = [(0, 3), (-2, -3), (3, 1), (-3, 1), (2, -3)]
    assert not is_convex(star)
    for call in (area, perimeter, centroid, is_convex):
        with pytest.raises(ValueError):
            call([(0, 0), (1, 1)])
