import pytest

from shop.coupons import *


def test_coupons():
    coupons = Coupons({"WELCOME": ("percent", 10), "FIVE": ("cents", 500)})
    assert coupons.discount("ann", 10000, ["WELCOME"]) == 1000
