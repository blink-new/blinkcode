import pytest

from games.fleet import *


def test_fleet():
    fleet = Fleet(3, {"boat": ("A1", 2, "right")})
    assert [fleet.shoot(square) for square in ["C3", "A1", "B1"]] == ["miss", "hit", "won"]
