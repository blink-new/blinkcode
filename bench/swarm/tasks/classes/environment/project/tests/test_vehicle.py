import pytest

from records.vehicle import *


def test_vehicle():
    item = Vehicle("seven", "s", 5)
    assert item.km == 5 and item.electric is False and item.repairs == []
    assert Vehicle.from_dict(item.to_dict()) == item
