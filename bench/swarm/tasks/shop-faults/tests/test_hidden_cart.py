# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from shop.cart import *


def test_hidden():
    cart = Cart()
    cart.add("shirt", 1000), cart.add("shirt", 1000, 2), cart.add("shirt", 800, 2), cart.add("cup", 5)
    assert [(l["sku"], l["price"], l["count"]) for l in cart.lines] == [("shirt", 1000, 3), ("shirt", 800, 2), ("cup", 5, 1)]
    cart.remove("shirt", 3)
    assert [(l["price"], l["count"]) for l in cart.lines] == [(1000, 2), (5, 1)] and cart.count("shirt") == 2 and cart.total() == 2005
    for bad in [("shirt", 3), ("hat", 1)]:
        with pytest.raises(ValueError):
            cart.remove(*bad)
    assert cart.count("shirt") == 2
    cart.remove("shirt")
    assert cart.count("shirt") == 1
    with pytest.raises(ValueError):
        cart.add("cup", 5, 0)
