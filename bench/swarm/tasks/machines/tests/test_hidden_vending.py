# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from machines.vending import *


def test_hidden():
    slots, coins = {"a": ["tea", 60, 2], "b": ["bar", 85, 1], "c": ["none", 5, 0], "d": ["dear", 500, 5]}, {50: 1, 20: 4, 5: 0}
    machine = Vending(slots, coins)
    def reason(slot):
        with pytest.raises(Refused) as caught:
            machine.buy(slot)
        return caught.value.reason
    assert [reason(slot) for slot in "zcab"] == ["unknown", "sold out", "credit", "credit"]
    machine.insert(100), machine.insert(20)
    assert machine.credit == 120 and machine.takings() == 130 and reason("b") == "change" and machine.credit == 120
    assert machine.cancel() == [100, 20] and machine.credit == 0 and machine.cancel() == [] and machine.takings() == 130
    machine.insert(20), machine.insert(100)
    assert machine.buy("a") == ("tea", [20, 20, 20]) and machine.takings() == 190, "50 and 10 isn't possible"
    for coin in (50, 20, 20):
        machine.insert(coin)
    assert reason("b") == "change" and machine.cancel() == [50, 20, 20]
    machine.insert(100), machine.insert(10)
    assert machine.buy("a") == ("tea", [50])
    assert reason("a") == "sold out"
    machine.refill("a", 1), machine.insert(50), machine.insert(10)
    assert machine.buy("a") == ("tea", []) and machine.takings() == 310
    for call in [lambda: machine.insert(1), lambda: machine.insert(True), lambda: machine.insert("5"), lambda: machine.refill("a", -1), lambda: machine.refill("z", 1)]:
        with pytest.raises(ValueError):
            call()
    assert slots["a"] == ["tea", 60, 2] and coins == {50: 1, 20: 4, 5: 0} and issubclass(Refused, ValueError)
