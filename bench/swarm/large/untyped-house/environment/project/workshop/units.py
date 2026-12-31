import re
from fractions import Fraction

_KINDS = {
    "length": {
        "mm": "0.001", "cm": "0.01", "m": "1", "km": "1000", "in": "0.0254", "ft": "0.3048", "yd": "0.9144",
        "mi": "1609.344",
    },
    "weight": {
        "mg": "0.001", "g": "1", "kg": "1000", "t": "1000000", "oz": "28.349523125", "lb": "453.59237",
    },
    "length3": {
        "ml": "0.000001", "cl": "0.00001", "dl": "0.0001", "l": "0.001", "gal": "0.003785411784",
        "qt": "0.000946352946", "pt": "0.000473176473", "cup": "0.0002365882365",
        "tbsp": "0.00001478676478125", "tsp": "0.00000492892159375",
    },
    "time": {"s": "1", "min": "60", "h": "3600", "d": "86400"},
}
_ROWS = [["mm", "cm", "m", "km"], ["mg", "g", "kg", "t"], ["ml", "l"], ["s", "min", "h", "d"]]


def _unit(name):
    top, slash, below = name.partition("/")
    if slash:
        (kind, size), (over, time) = _unit(top), _unit(below)
        if over != "time" or kind == "time" or "/" in below:
            raise ValueError(f"unknown unit {name!r}")
        return f"{kind}/time", size / time
    for kind, units in _KINDS.items():
        if name in units:
            return kind, Fraction(units[name])
    found = re.fullmatch(r"([a-z]+)([23])", name)
    if found and found[1] in _KINDS["length"]:
        return f"length{found[2]}", Fraction(_KINDS["length"][found[1]]) ** int(found[2])
    raise ValueError(f"unknown unit {name!r}")


def convert(value, unit, to):
    if isinstance(value, float):
        raise TypeError("a float isn't exact")
    value = Fraction(value)
    if unit in ("C", "F", "K") and to in ("C", "F", "K"):
        kelvin = {"C": value + Fraction("273.15"), "F": (value + Fraction("459.67")) * 5 / 9, "K": value}[unit]
        if kelvin < 0:
            raise ValueError("nothing is that cold")
        return {"C": kelvin - Fraction("273.15"), "F": kelvin * 9 / 5 - Fraction("459.67"), "K": kelvin}[to]
    (kind, size), (other, target) = _unit(unit), _unit(to)
    if kind != other:
        raise ValueError(f"{unit} can't become {to}")
    return value * size / target


def simplest(value, unit):
    row = next((row for row in _ROWS if unit in row), None)
    if row is None:
        raise ValueError(f"{unit} is in no row")
    for name in reversed(row):
        found = convert(value, unit, name)
        if abs(found) >= 1:
            return found, name
    return convert(value, unit, row[0]), row[0]
