import pytest

from workshop.invoices import *


def test_invoices():
    from datetime import date
    invoices = Invoices()
    numbers = [invoices.create(day, [(5, 1, 0)]) for day in (date(2024, 12, 30), date(2025, 1, 1), date(2024, 12, 31), date(2025, 1, 2))]
    assert numbers == ["2024-00001", "2025-00001", "2024-00002", "2025-00002"]
    for _ in range(1100):
        last = invoices.create(date(2023, 1, 1), [(5, 1, 0)])
    assert last == "2023-01100" and invoices.listing(2023) == sorted(invoices.listing(2023)) == [f"2023-{n:05}" for n in range(1, 1101)] and invoices.listing(1999) == []
    with pytest.raises(ValueError):
        invoices.create(date(2024, 1, 1), iter([]))
    assert invoices.create(date(2024, 1, 1), iter([(10, 1, 5), (10, 1, 5), (99, 3, 7)])) == "2024-00003", "a refused one uses up no number"
    assert invoices.total("2024-00003") == 11 + 11 + 297 + 21
    with pytest.raises(KeyError):
        invoices.total("2024-99999")
