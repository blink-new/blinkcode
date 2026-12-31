#!/bin/sh
# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
cat > /app/measures/units.py <<'END_OF_FILE'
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
END_OF_FILE
cat > /app/measures/amounts.py <<'END_OF_FILE'
import re
from fractions import Fraction

_SIGNS = {
    "⅛": Fraction(1, 8), "¼": Fraction(1, 4), "⅓": Fraction(1, 3), "⅜": Fraction(3, 8), "½": Fraction(1, 2),
    "⅝": Fraction(5, 8), "⅔": Fraction(2, 3), "¾": Fraction(3, 4), "⅞": Fraction(7, 8),
}
_ONE = rf"(?:[0-9]+\s+[0-9]+/[0-9]+|[0-9]+/[0-9]+|[0-9]+\s?[{''.join(_SIGNS)}]|[{''.join(_SIGNS)}]|[0-9]+\.[0-9]+|[0-9]+)"
_AMOUNT = re.compile(rf"({_ONE})(?:\s*(?:[-–]|\bto\b)\s*({_ONE}))?(?![0-9/.]*[0-9/])\s*(.*)", re.DOTALL)


def _number(text):
    total = Fraction(0)
    for part in re.findall(rf"[0-9]+/[0-9]+|[0-9.]+|[{''.join(_SIGNS)}]", text):
        if part in _SIGNS:
            total += _SIGNS[part]
        elif re.search(r"/0+$", part):
            raise ValueError(f"{part} is no number")
        else:
            total += Fraction(part)
    return total


def parse(text):
    text = text.strip()
    found = _AMOUNT.fullmatch(text)
    if not found:
        if re.match(rf"[0-9{''.join(_SIGNS)}]", text):
            raise ValueError(f"can't read {text!r}")
        return None, None, text
    low = _number(found[1])
    high = _number(found[2]) if found[2] else low
    if high < low:
        raise ValueError(f"the range goes down: {text!r}")
    return low, high, found[3].strip()


def show(value):
    value = Fraction(value)
    if value < 0:
        raise ValueError("there is no amount below zero")
    if value >= 10:
        return str((2 * value + 1) // 2)
    whole, rest = divmod(value, 1)
    choices = [(Fraction(0), ""), *((part, sign) for sign, part in _SIGNS.items()), (Fraction(1), "up")]
    if whole == 0 and rest:
        choices = choices[1:]
    part, sign = min(choices, key=lambda choice: (abs(choice[0] - rest), -choice[0]))
    if sign == "up":
        whole, sign = whole + 1, ""
    return f"{whole or ''}{sign}" if sign else str(whole)


def show_range(low, high):
    one, two = show(low), show(high)
    return one if one == two else f"{one}–{two}"
END_OF_FILE
cat > /app/measures/scaling.py <<'END_OF_FILE'
from fractions import Fraction
from math import ceil


class Recipe:
    def __init__(self, title, serves, lines):
        if serves < 1:
            raise ValueError("a recipe serves somebody")
        self.title, self.serves = title, serves
        self.lines = [
            (None if amount is None else Fraction(amount), unit, name) for amount, unit, name in lines
        ]

    def scale(self, serves):
        if serves < 1:
            raise ValueError("a recipe serves somebody")
        times, lines = Fraction(serves) / self.serves, []
        for amount, unit, name in self.lines:
            if amount is not None and unit != "pinch" and not name.lower().startswith("to taste"):
                amount *= times
                if unit is None:
                    amount = Fraction(ceil(amount * 2), 2)
            lines.append((amount, unit, name))
        return Recipe(self.title, serves, lines)

    def add(self, other):
        if other.serves != self.serves:
            raise ValueError("they serve another number of people")
        return Recipe(f"{self.title} and {other.title}", self.serves, _joined([*self.lines, *other.lines]))

    def total(self, name):
        found = {}
        for amount, unit, other in self.lines:
            if other.lower() == name.lower() and amount is not None:
                found[unit] = found.get(unit, 0) + amount
        return found


def _joined(lines):
    found = {}
    for amount, unit, name in lines:
        key = (name.lower(), unit, amount is None)
        if key in found and amount is not None:
            found[key] = (found[key][0] + amount, unit, found[key][2])
        else:
            found.setdefault(key, (amount, unit, name))
    return list(found.values())


def shopping(recipes):
    lines = _joined([line for recipe in recipes for line in recipe.lines])
    counted = {name.lower() for amount, _, name in lines if amount is not None}
    wanted = [
        (Fraction(ceil(amount)) if amount is not None and unit is None else amount, unit, name)
        for amount, unit, name in lines
        if amount is not None or name.lower() not in counted
    ]
    return sorted(wanted, key=lambda line: (line[2].lower(), line[1] is not None, line[1] or ""))
END_OF_FILE
cat > /app/measures/nutrition.py <<'END_OF_FILE'
from fractions import Fraction
from math import floor


def nutrition(items, foods):
    for name, grams in items.items():
        if name not in foods or grams < 0:
            raise ValueError(f"{name} can't be counted")
    names = dict.fromkeys(value for name in items for value in foods[name])
    return {
        value: sum((Fraction(grams) * Fraction(foods[name].get(value, 0)) / 100 for name, grams in items.items()), Fraction(0))
        for value in names
    }


def per_portion(sums, portions):
    if portions <= 0:
        raise ValueError("there must be a portion")
    return {name: Fraction(value) / portions for name, value in sums.items()}


def _short(value):
    if 0 < value < Fraction(1, 20):
        return "<0.1"
    whole, tenth = divmod(floor(value * 10 + Fraction(1, 2)), 10)
    return f"{whole}.{tenth}" if tenth else str(whole)


def label(sums):
    lines = [f"kcal {floor(sums['kcal'] + Fraction(1, 2))}"] if "kcal" in sums else []
    return lines + [f"{name} {_short(sums[name])} g" for name in sorted(sums) if name != "kcal"]


def energy(sums):
    return sum(sums.get(name, 0) * kcal for name, kcal in {"protein": 4, "carbs": 4, "fat": 9, "fibre": 2}.items())


def fits(sums, limits):
    found = []
    for name, (least, most) in sorted(limits.items()):
        value = Fraction(sums.get(name, 0))
        if least is not None and value < Fraction(least):
            found.append(f"{name} is {_short(Fraction(least) - value)} below {least}")
        if most is not None and value > Fraction(most):
            found.append(f"{name} is {_short(value - Fraction(most))} above {most}")
    return found
END_OF_FILE
cat > /app/measures/timers.py <<'END_OF_FILE'
import re
from fractions import Fraction

_UNITS = r"(seconds?|secs?|minutes?|mins?|hours?|hrs?|h)\b"
_NUMBER = r"(?:[0-9]+\s+[0-9]+/[0-9]+|[0-9]+/[0-9]+|[0-9]+(?:\.[0-9]+)?|\bhalf\s+an?\b|\ban?\b)"
_TIME = re.compile(rf"({_NUMBER})(?:\s*(?:-|–|\bto\b)\s*({_NUMBER}))?\s*{_UNITS}", re.IGNORECASE)


def _number(text):
    text = text.lower()
    if text.startswith("half"):
        return Fraction(1, 2)
    return Fraction(1) if text in ("a", "an") else sum(map(Fraction, text.split()))


def parse_times(text):
    found, last, before = [], None, None
    for match in _TIME.finditer(text):
        size = {"s": 1, "m": 60, "h": 3600}[match[3][0].lower()]
        low = _number(match[1]) * size
        high = _number(match[2]) * size if match[2] else low
        between = text[last:match.start()] if last is not None else ""
        if last is not None and size < before and re.fullmatch(r"\s+(?:and\s+)?", between):
            found[-1] = (found[-1][0] + low, found[-1][1] + high)
        else:
            found.append((low, high))
        last, before = match.end(), size
    return found


def schedule(dishes, ready):
    busy, plans = [], {}
    for dish, steps in dishes.items():
        end, plan = ready, []
        for name, seconds, needs_hands in reversed(steps):
            if seconds < 0:
                raise ValueError(f"{name} takes no time")
            start = end - seconds
            if needs_hands and seconds:
                # From the latest one on: a step before it may still be in the way.
                for from_, to in sorted(busy, reverse=True):
                    if from_ < start + seconds and start < to:
                        start = from_ - seconds
                busy.append((start, start + seconds))
            plan.append((name, start, start + seconds))
            end = start
        plans[dish] = plan[::-1]
    return plans
END_OF_FILE
