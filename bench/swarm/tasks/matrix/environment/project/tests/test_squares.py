import pytest

from matrix.squares import *


def test_squares():
    assert is_magic([[2, 7, 6], [9, 5, 1], [4, 3, 8]]) and is_magic(magic(3))
    assert is_latin([[1, 2], [2, 1]])
