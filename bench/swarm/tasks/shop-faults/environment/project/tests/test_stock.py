import pytest

from shop.stock import *


def test_stock():
    stock = Stock({"lamp": 2})
    stock.reserve("o1", {"lamp": 1})
    assert stock.free("lamp") == 1
