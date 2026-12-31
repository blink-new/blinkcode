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
