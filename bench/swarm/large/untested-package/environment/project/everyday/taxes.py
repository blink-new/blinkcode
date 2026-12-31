from fractions import Fraction
from math import floor


def _round(exact):
    size = floor(abs(exact) + Fraction(1, 2))
    return -size if exact < 0 else size


def income_tax(cents, brackets):
    brackets = sorted((start, Fraction(str(percent))) for start, percent in brackets)
    starts = [start for start, _ in brackets]
    if cents < 0 or len(set(starts)) != len(starts):
        raise ValueError("wrong income or brackets")
    total = Fraction(0)
    for (start, percent), end in zip(brackets, starts[1:] + [cents]):
        total += max(0, min(cents, max(end, start)) - start) * percent / 100
    return _round(total)


def sales_tax(lines, percent, included=False):
    total, percent = sum(lines), Fraction(str(percent))
    if included:
        net = _round(total * 100 / (100 + percent))
        return net, total - net, total
    tax = _round(total * percent / 100)
    return total, tax, total + tax


def per_line(lines, percent):
    exact = [line * Fraction(str(percent)) / 100 for line in lines]
    parts = [floor(tax) for tax in exact]
    order = sorted(range(len(parts)), key=lambda at: parts[at] - exact[at])
    for at in order[: _round(sum(exact)) - sum(parts)]:
        parts[at] += 1
    return parts
