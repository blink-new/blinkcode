# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from machines.elevator import *


def test_hidden():
    def run(lift, most=60):
        steps = []
        while (step := lift.step()) != "wait" and len(steps) < most:
            steps.append(step)
        return " ".join(steps)
    lift = Elevator(10, start=4)
    lift.go(7), lift.call(5, "down"), lift.call(6, "up"), lift.call(8, "down"), lift.go(2)
    assert run(lift) == "up up open 6 up open 7 up open 8 down down down open 5 down down down open 2" and lift.floor == 2 and lift.way is None
    near = Elevator(10, start=5)
    near.go(8), near.go(3), near.call(3, "up")
    assert near.step() == "down" and near.way == "down" and run(near) == "down open 3 up up up up up open 8"
    same = Elevator(9, start=4)
    same.go(6), same.go(2)
    assert run(same) == "down down open 2 up up up up open 6"
    here = Elevator(3)
    here.call(0, "up")
    assert here.step() == "open 0" and here.step() == "wait"
    both = Elevator(6)
    both.go(4), both.call(2, "up"), both.call(2, "down")
    assert run(both) == "up up open 2 up up open 4 down down open 2"
    top = Elevator(4)
    top.call(3, "down"), top.go(1)
    assert top.step() == "up" and top.step() == "open 1" and top.way == "up"
    top.go(0)
    assert run(top) == "up up open 3 down down down open 0"
    late = Elevator(5)
    late.go(3)
    late.step()
    late.go(1)
    assert late.step() == "open 1" and run(late) == "up up open 3"
    for call in [lambda: late.go(5), lambda: late.go(-1), lambda: late.call(0, "down"), lambda: late.call(4, "up"), lambda: late.call(2, "left"), lambda: late.go("1"), lambda: Elevator(0), lambda: Elevator(3, 3)]:
        with pytest.raises(ValueError):
            call()
    assert late.step() == "wait"
