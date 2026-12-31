import pytest

from planning.rooms import *


def test_rooms():
    assert fits([(1, 2), (2, 3)]) and not fits([(1, 3), (2, 4)])
    assert rooms({"a": (0, 5), "b": (1, 3), "c": (3, 6)}) == {"a": 0, "b": 1, "c": 1}
