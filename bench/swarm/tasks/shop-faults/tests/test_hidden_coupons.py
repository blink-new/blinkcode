# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from shop.coupons import *


def test_hidden():
    coupons = Coupons({"Welcome": ("percent", 10), "FIVE": ("cents", 500), "TEN": ("cents", 1000)})
    assert coupons.discount("ann", 10000, ["FIVE", " welcome "]) == 500 + 950
    for codes in [["WELCOME"], ["welcome"], [" five"]]:
        with pytest.raises(CouponError):
            coupons.discount("ann", 10000, codes)
    assert coupons.discount("bob", 700, ["ten", "FIVE"]) == 700
    with pytest.raises(CouponError):
        coupons.discount("cy", 1000, ["ten", "TEN"])
    with pytest.raises(CouponError):
        coupons.discount("cy", 1000, ["ten", "none"])
    assert coupons.discount("cy", 1000, ["ten"]) == 1000, "a refused order uses nothing up"
    assert coupons.discount("dan", 999, ["welcome"]) == 99 and coupons.discount("eve", 0, ["five"]) == 0 and coupons.discount("fay", 5, []) == 0
