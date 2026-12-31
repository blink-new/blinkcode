import pytest

from records.device import *


def test_device():
    item = Device("seven", "s", 5)
    assert item.watts == 5 and item.online is False and item.errors == []
    assert Device.from_dict(item.to_dict()) == item
