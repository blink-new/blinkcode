import pytest

from graphs.groups import *


def test_groups():
    assert components([(1, 2), (3, 4), (2, 5)]) == [[1, 2, 5], [3, 4]]
    assert bridges([(1, 2), (2, 3), (3, 1), (3, 4)]) == [(3, 4)]
