# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from shop.stock import *


def test_hidden():
    stock = Stock({"lamp": 1, "cup": 5})
    stock.reserve("o1", {"lamp": 1})
    with pytest.raises(OutOfStock):
        stock.reserve("o2", {"cup": 2, "lamp": 1})
    assert stock.free("cup") == 5 and stock.free("lamp") == 0 and stock.free("none") == 0
    stock.release("o1")
    assert stock.free("lamp") == 1
    for call in (stock.release, stock.ship):
        with pytest.raises(KeyError):
            call("o1")
    stock.reserve("o2", {"cup": 4}), stock.reserve("o2", {"cup": 5, "lamp": 1})
    assert stock.free("cup") == 0
    with pytest.raises(OutOfStock):
        stock.reserve("o2", {"cup": 6})
    assert stock.free("cup") == 0 and stock.free("lamp") == 0
    stock.ship("o2")
    assert stock.free("cup") == 0 and stock.free("lamp") == 0
    with pytest.raises(OutOfStock):
        stock.reserve("o3", {"lamp": 1})
    with pytest.raises(KeyError):
        stock.release("o2")
    mine = {"cup": 1}
    fresh = Stock({"cup": 1})
    fresh.reserve("o", mine)
    mine["cup"] = 0
    assert fresh.free("cup") == 0
