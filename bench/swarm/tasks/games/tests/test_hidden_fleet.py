# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from games.fleet import *


def test_hidden():
    ships = {"big": ("B2", 3, "down"), "small": ("D1", 1, "right"), "wide": ("D4", 2, "right")}
    fleet = Fleet(5, ships)
    assert fleet.sea(hidden=False) == ["...S.", ".S...", ".S...", ".S.SS", "....."] and fleet.sea() == ["....."] * 5
    assert [fleet.shoot(square) for square in ["B2", "A1", "D1", "B4", "B3", "E4"]] == ["hit", "miss", "sunk small", "hit", "sunk big", "hit"]
    assert fleet.sea() == ["o..#.", ".#...", ".#...", ".#..x", "....."] and fleet.sea(False)[3] == ".#.Sx"
    for bad in ["B2", "F1", "A6", "a1", "A0", "A01", "", "11", "A1 "]:
        with pytest.raises(ValueError):
            fleet.shoot(bad)
    assert fleet.shoot("D4") == "won"
    with pytest.raises(ValueError):
        fleet.shoot("E5")
    for bad in [{"a": ("A1", 2, "right"), "b": ("C2", 1, "down")}, {"a": ("A1", 1, "right"), "b": ("A1", 1, "right")}, {"a": ("E1", 2, "right")}, {"a": ("A5", 2, "down")}, {"a": ("A1", 0, "down")}, {"a": ("A1", 1, "up")}, {"a": ("Z9", 1, "down")}]:
        with pytest.raises(ValueError):
            Fleet(5, bad)
    assert Fleet(5, {"a": ("A1", 2, "right"), "b": ("D1", 1, "down"), "c": ("A3", 5, "right")}).shoot("E3") == "hit" and Fleet(12, {"a": ("L12", 1, "down")}).shoot("L12") == "won"
    for bad in (0, 27):
        with pytest.raises(ValueError):
            Fleet(bad, {})
