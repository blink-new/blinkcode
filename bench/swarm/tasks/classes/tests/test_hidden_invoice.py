# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from records.invoice import *


def test_hidden():
    import dataclasses
    one, two = Invoice(7, "b", 5), Invoice(number=3, customer="a", cents=9, paid=True, notes=["x"])
    assert dataclasses.is_dataclass(Invoice) and [about.name for about in dataclasses.fields(Invoice)] == ["number", "customer", "cents", "paid", "notes"]
    one.notes.append("y")
    assert Invoice(7, "b", 5).notes == [] and one != Invoice(7, "b", 5)
    assert two.to_dict() == {"number": 3, "customer": "a", "cents": 9, "paid": True, "notes": ["x"]} and Invoice.from_dict(two.to_dict()) == two
    copied = two.to_dict()
    copied["notes"].append("z")
    assert two.notes == ["x"] and Invoice.from_dict({"number": 3, "customer": "a", "cents": 0}).paid is False
    given = ["p"]
    three = Invoice(3, "a", 1, notes=given)
    given.append("q")
    assert three.notes == ["p"]
    changed = with_paid(one, True)
    assert changed.paid is True and one.paid is False and changed is not one and with_paid(one).paid is True
    changed.notes.append("w")
    assert one.notes == ["y"]
    for bad in [(7, "b", "5"), (7, 5, 5), (7, "b", True), (7, "b", 5, 1), (7, "b", 5, True, ("x",)), (None, "b", 5)]:
        with pytest.raises(TypeError):
            Invoice(*bad)
    with pytest.raises(ValueError):
        Invoice(7, "b", -1)
    with pytest.raises(TypeError):
        Invoice.from_dict({"number": 7})
    with pytest.raises(ValueError, match="unknown: aa, zz"):
        Invoice.from_dict({**two.to_dict(), "zz": 1, "aa": 2})
    assert total_cents([one, two, three]) == 15 and total_cents([]) == 0
    same = Invoice(7, "a", 9)
    found = by_customer([one, three, two, same])
    assert list(found) == ["a", "b"] and found["b"] == [one] and found["a"] == sorted([two, same], key=lambda item: item.number) + [three] and by_customer([]) == {}
