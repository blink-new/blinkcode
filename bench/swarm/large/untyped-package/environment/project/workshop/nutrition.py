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
