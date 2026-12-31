import pytest

from records.invoice import *


def test_invoice():
    item = Invoice(7, "s", 5)
    assert item.cents == 5 and item.paid is False and item.notes == []
    assert Invoice.from_dict(item.to_dict()) == item
