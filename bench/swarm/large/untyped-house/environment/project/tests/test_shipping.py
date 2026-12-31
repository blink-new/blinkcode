import pytest

from workshop.shipping import *


def test_shipping():
    assert price("home", 500) == 295 and price("home", 501) == 495 and price("home", 2000) == 495 and price("islands", 2000) == 995 and price("home", 1) == 295
    assert price("islands", 100, 9000) == 595 and price("home", 100, 5000) == 0 and price("home", 100, 4999) == 295 and price("world", 100, 5000) == 1295 and price("home", 99999, 5000) == 0
    assert price("home", 10000) == 995 and price("home", 10001) == 995 + 295 and price("world", 6500) == 3 * 2495 + 1295 and price("world", 4000) == 2 * 2495
    with pytest.raises(KeyError):
        price("moon", 100)
    for bad in (0, -5):
        with pytest.raises(ValueError):
            price("home", bad)
