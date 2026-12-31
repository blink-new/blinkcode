# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from station.values import *


def test_hidden():
    assert decode(bytes([1, 0xFF, 0xCE])) == {"temperature": -5.0} and decode(bytes([1, 0x80, 0])) == {"temperature": -3276.8} and decode(bytes([3, 0x27, 0x95])) == {"pressure": 1013.3} and decode(bytes([3, 0xFF, 0xFF])) == {"pressure": 6553.5}
    assert decode(bytes([4, 1, 0xF4, 180])) == {"wind": 5.0, "direction": 270.0} and decode(bytes([4, 0, 5, 239])) == {"wind": 0.05, "direction": 358.5} and decode(b"") == {}
    assert decode(bytes([2, 100, 2, 0, 1, 0, 1])) == {"humidity": 0, "temperature": 0.1}
    for bad in [[9], [1, 5], [2], [4, 0, 5], [2, 101], [4, 0, 5, 240], [2, 50, 0], [3, 1, 1, 3, 1]]:
        with pytest.raises(ValueError):
            decode(bytes(bad))
