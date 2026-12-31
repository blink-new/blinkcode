import pytest

from money.taxes import *


def test_taxes():
    assert income_tax(20000, [(0, 10), (10000, 20)]) == 3000
    assert sales_tax([1000], 19) == (1000, 190, 1190)
