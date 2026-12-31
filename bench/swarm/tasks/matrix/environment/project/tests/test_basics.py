import pytest

from matrix.basics import *


def test_basics():
    assert multiply([[1, 2]], [[3], [4]]) == [[11]]
    assert turn([[1, 2], [3, 4]]) == [[3, 1], [4, 2]]
