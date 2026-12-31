# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from records.device import *


def test_hidden():
    import dataclasses
    one, two = Device("seven", "b", 5), Device(serial="three", owner="a", watts=9, online=True, errors=["x"])
    assert dataclasses.is_dataclass(Device) and [about.name for about in dataclasses.fields(Device)] == ["serial", "owner", "watts", "online", "errors"]
    one.errors.append("y")
    assert Device("seven", "b", 5).errors == [] and one != Device("seven", "b", 5)
    assert two.to_dict() == {"serial": "three", "owner": "a", "watts": 9, "online": True, "errors": ["x"]} and Device.from_dict(two.to_dict()) == two
    copied = two.to_dict()
    copied["errors"].append("z")
    assert two.errors == ["x"] and Device.from_dict({"serial": "three", "owner": "a", "watts": 0}).online is False
    given = ["p"]
    three = Device("three", "a", 1, errors=given)
    given.append("q")
    assert three.errors == ["p"]
    changed = with_online(one, True)
    assert changed.online is True and one.online is False and changed is not one and with_online(one).online is True
    changed.errors.append("w")
    assert one.errors == ["y"]
    for bad in [("seven", "b", "5"), ("seven", 5, 5), ("seven", "b", True), ("seven", "b", 5, 1), ("seven", "b", 5, True, ("x",)), (None, "b", 5)]:
        with pytest.raises(TypeError):
            Device(*bad)
    with pytest.raises(ValueError):
        Device("seven", "b", -1)
    with pytest.raises(TypeError):
        Device.from_dict({"serial": "seven"})
    with pytest.raises(ValueError, match="unknown: aa, zz"):
        Device.from_dict({**two.to_dict(), "zz": 1, "aa": 2})
    assert total_watts([one, two, three]) == 15 and total_watts([]) == 0
    same = Device("seven", "a", 9)
    found = by_owner([one, three, two, same])
    assert list(found) == ["a", "b"] and found["b"] == [one] and found["a"] == sorted([two, same], key=lambda item: item.serial) + [three] and by_owner([]) == {}
