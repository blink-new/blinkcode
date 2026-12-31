# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from measures.units import *


def test_hidden():
    from fractions import Fraction as F
    for value, unit, to, wanted in [
        (1, "mi", "km", F("1.609344")), (1, "lb", "oz", 16), (1, "gal", "cup", 16), (1, "cup", "tbsp", 16), (1, "tbsp", "tsp", 3), (1, "gal", "l", F("3.785411784")), (2, "qt", "pt", 4), (1, "yd", "ft", 3),
        (1, "m2", "cm2", 10000), (1, "ft2", "in2", 144), (1, "cm3", "ml", 1), (1, "m3", "l", 1000), (36, "km/h", "m/s", 10), (60, "mi/h", "ft/s", 88), (6, "l/min", "ml/s", 100), (1, "kg/d", "g/h", F(1000, 24)), (90, "min", "h", F(3, 2)),
        (100, "C", "F", 212), (-40, "F", "C", -40), (0, "K", "C", F("-273.15")), ("98.6", "F", "C", 37), (5, "C", "C", 5), (F(1, 3), "h", "min", 20),
    ]:
        assert convert(value, unit, to) == wanted, (value, unit, to)
    assert isinstance(convert(1, "m", "m"), F)
    for bad in [(1, "m", "g"), (1, "m2", "m"), (1, "foo", "m"), (1, "C", "m"), (-1, "K", "C"), (-460, "F", "C"), (1, "g2", "g2"), (1, "m/m", "m/m"), (1, "m4", "m4"), ("abc", "m", "m"), (1, "m/s/s", "m/s/s"), (1, "s/s", "s/s"), (1, "", "m")]:
        with pytest.raises(ValueError):
            convert(*bad)
    with pytest.raises(TypeError):
        convert(1.5, "m", "km")
    assert simplest(1500, "m") == (F(3, 2), "km") and simplest("0.5", "mm") == (F(1, 2), "mm") and simplest(-90, "s") == (F(-3, 2), "min") and simplest(0, "kg") == (0, "mg") and simplest(100, "cm") == (1, "m") and simplest(5000, "ml") == (5, "l") and simplest(10**7, "g") == (10, "t") and simplest(48, "h") == (2, "d")
    with pytest.raises(ValueError):
        simplest(1, "ft")
