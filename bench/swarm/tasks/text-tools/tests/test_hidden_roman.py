# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from texttools.roman import *


def test_hidden():
    assert to_roman(1994) == "MCMXCIV" and to_roman(3999) == "MMMCMXCIX" and to_roman(444) == "CDXLIV"
    assert all(from_roman(to_roman(n)) == n for n in range(1, 4000))
    assert from_roman("mcmxciv") == 1994
    for bad in ["IIII", "VX", "IC", "IXI", "", " X", "X ", "MMMM", "ABC", "VV", "IVI", "XCX"]:
        with pytest.raises(ValueError):
            from_roman(bad)
    for bad in [0, 4000, -1, 1.0, True, "5"]:
        with pytest.raises(ValueError):
            to_roman(bad)
