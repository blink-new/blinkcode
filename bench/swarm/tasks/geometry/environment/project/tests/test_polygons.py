import pytest

from geometry.polygons import *


def test_polygons():
    square = [(0, 0), (2, 0), (2, 2), (0, 2)]
    assert area(square) == 4 and perimeter(square) == 8 and contains(square, (1, 1))
