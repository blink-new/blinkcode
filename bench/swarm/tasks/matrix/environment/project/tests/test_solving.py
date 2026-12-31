import pytest

from matrix.solving import *


def test_solving():
    from fractions import Fraction
    assert solve([[2, 1], [1, 3]], [3, 5]) == [Fraction(4, 5), Fraction(7, 5)]
    assert determinant([[1, 2], [3, 4]]) == -2
