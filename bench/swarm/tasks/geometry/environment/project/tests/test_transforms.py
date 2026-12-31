import pytest

from geometry.transforms import *


def test_transforms():
    assert apply(move(1, 2), [(0, 0)]) == [(1, 2)]
    assert apply(rotate(90), [(1, 0)]) == [(0, 1)]
