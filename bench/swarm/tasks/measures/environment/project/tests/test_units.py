import pytest

from measures.units import *


def test_units():
    assert convert(1, "ft", "in") == 12 and convert("1.5", "km", "m") == 1500
    assert simplest(1500, "m") == (convert(3, "m", "m") / 2, "km")
