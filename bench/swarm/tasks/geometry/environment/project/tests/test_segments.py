import pytest

from geometry.segments import *


def test_segments():
    assert length((0, 0), (3, 4)) == 5
    assert crossing((0, 0), (2, 2), (0, 2), (2, 0)) == (1, 1)
