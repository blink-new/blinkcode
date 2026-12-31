import pytest

from money.ledger import *


def test_ledger():
    books = Ledger()
    assert books.post("2024-05-01", [("assets:bank", 500), ("income", -500)]) == 1
    assert books.balance("assets") == 500
