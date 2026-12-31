import pytest

from shop.invoices import *


def test_invoices():
    from datetime import date
    invoices = Invoices()
    assert invoices.create(date(2024, 5, 1), [(1000, 1, 19)]) == "2024-00001" and invoices.total("2024-00001") == 1190
