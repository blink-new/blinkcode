# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from money.taxes import *


def test_hidden():
    usual = [(4000000, 40), (1000000, "12.5"), (2000000, 25)]
    assert income_tax(500000, usual) == 0 and income_tax(1000000, usual) == 0 and income_tax(1000004, usual) == 1 and income_tax(1000003, usual) == 0
    assert income_tax(5000000, usual) == 125000 + 500000 + 400000 and income_tax(0, []) == 0 and income_tax(100, []) == 0
    assert income_tax(5, [(0, 10)]) == 1 and income_tax(15, [(0, 10)]) == 2
    for bad in [(-1, usual), (5, [(0, 1), (0, 2)])]:
        with pytest.raises(ValueError):
            income_tax(*bad)
    assert sales_tax([199, 199, 199], "7.25") == (597, 43, 640) and sales_tax([-50], 5) == (-50, -3, -53) and sales_tax([], 5) == (0, 0, 0)
    assert sales_tax([1190], 19, included=True) == (1000, 190, 1190) and sales_tax([100, 1], 7, included=True) == (94, 7, 101) and sales_tax([10], "0") == (10, 0, 10)
    assert per_line([199, 199, 199], "7.25") == [15, 14, 14] and per_line([10, 10], 5) == [1, 0] and per_line([], 5) == [] and per_line([30, 45, 0], 10) == [3, 5, 0] and per_line([15, 15], 10) == [2, 1]
