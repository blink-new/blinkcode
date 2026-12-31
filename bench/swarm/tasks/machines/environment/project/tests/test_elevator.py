import pytest

from machines.elevator import *


def test_elevator():
    lift = Elevator(5)
    lift.go(2)
    assert [lift.step() for _ in range(4)] == ["up", "up", "open 2", "wait"]
