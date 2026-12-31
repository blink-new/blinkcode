import pytest

from machines.vending import *


def test_vending():
    machine = Vending({"A1": ["tea", 120, 1]}, {20: 5, 10: 1})
    machine.insert(200)
    assert machine.buy("A1") == ("tea", [20, 20, 20, 20]) and machine.credit == 0
