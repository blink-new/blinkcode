import pytest

from shop.cart import *


def test_cart():
    cart = Cart()
    cart.add("shirt", 1000), cart.add("cup", 500, 2)
    assert cart.total() == 2000 and cart.count() == 3
