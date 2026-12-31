# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from records.vehicle import *


def test_hidden():
    import dataclasses
    one, two = Vehicle("seven", "b", 5), Vehicle(plate="three", brand="a", km=9, electric=True, repairs=["x"])
    assert dataclasses.is_dataclass(Vehicle) and [about.name for about in dataclasses.fields(Vehicle)] == ["plate", "brand", "km", "electric", "repairs"]
    one.repairs.append("y")
    assert Vehicle("seven", "b", 5).repairs == [] and one != Vehicle("seven", "b", 5)
    assert two.to_dict() == {"plate": "three", "brand": "a", "km": 9, "electric": True, "repairs": ["x"]} and Vehicle.from_dict(two.to_dict()) == two
    copied = two.to_dict()
    copied["repairs"].append("z")
    assert two.repairs == ["x"] and Vehicle.from_dict({"plate": "three", "brand": "a", "km": 0}).electric is False
    given = ["p"]
    three = Vehicle("three", "a", 1, repairs=given)
    given.append("q")
    assert three.repairs == ["p"]
    changed = with_electric(one, True)
    assert changed.electric is True and one.electric is False and changed is not one and with_electric(one).electric is True
    changed.repairs.append("w")
    assert one.repairs == ["y"]
    for bad in [("seven", "b", "5"), ("seven", 5, 5), ("seven", "b", True), ("seven", "b", 5, 1), ("seven", "b", 5, True, ("x",)), (None, "b", 5)]:
        with pytest.raises(TypeError):
            Vehicle(*bad)
    with pytest.raises(ValueError):
        Vehicle("seven", "b", -1)
    with pytest.raises(TypeError):
        Vehicle.from_dict({"plate": "seven"})
    with pytest.raises(ValueError, match="unknown: aa, zz"):
        Vehicle.from_dict({**two.to_dict(), "zz": 1, "aa": 2})
    assert total_km([one, two, three]) == 15 and total_km([]) == 0
    same = Vehicle("seven", "a", 9)
    found = by_brand([one, three, two, same])
    assert list(found) == ["a", "b"] and found["b"] == [one] and found["a"] == sorted([two, same], key=lambda item: item.plate) + [three] and by_brand([]) == {}
