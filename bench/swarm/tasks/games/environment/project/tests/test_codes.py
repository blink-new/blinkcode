import pytest

from games.codes import *


def test_codes():
    assert judge("AABB", "ABAB") == (2, 2) and judge("ABCD", "EEEE") == (0, 0)
    assert possible("AB", 2, [("AA", (1, 0))]) == ["AB", "BA"]
