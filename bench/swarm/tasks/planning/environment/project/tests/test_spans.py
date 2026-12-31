import pytest

from planning.spans import *


def test_spans():
    assert union([(1, 3), (2, 5), (7, 8)]) == [(1, 5), (7, 8)]
    assert subtract([(0, 10)], [(3, 4)]) == [(0, 3), (4, 10)]
