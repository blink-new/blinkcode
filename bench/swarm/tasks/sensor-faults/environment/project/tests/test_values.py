import pytest

from station.values import *


def test_values():
    assert decode(bytes([1, 0, 215, 2, 40])) == {"temperature": 21.5, "humidity": 40}
