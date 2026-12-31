import pytest

from shop.shipping import *


def test_shipping():
    assert price("home", 400) == 295 and price("home", 3000) == 695
