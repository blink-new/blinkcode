import pytest

from money.loans import *


def test_loans():
    assert payment(120000, 0, 12) == 10000
    assert schedule(100, 0, 1) == [{"month": 1, "interest": 0, "principal": 100, "payment": 100, "left": 0}]
