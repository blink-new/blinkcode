from fractions import Fraction


def _checked(a, square=True):
    if not a or not a[0] or any(len(row) != len(a[0]) for row in a) or square and len(a) != len(a[0]):
        raise ValueError("the sizes don't fit")
    return [[Fraction(value) for value in row] for row in a]


def _reduce(rows, columns):
    """Clears column after column. Gives how many had something to clear with, and the factor."""
    at, factor = 0, Fraction(1)
    for column in range(columns):
        best = next((row for row in range(at, len(rows)) if rows[row][column]), None)
        if best is None:
            factor = Fraction(0)
            continue
        if best != at:
            rows[at], rows[best], factor = rows[best], rows[at], -factor
        lead = rows[at][column]
        factor *= lead
        rows[at] = [value / lead for value in rows[at]]
        for row in range(len(rows)):
            if row != at and rows[row][column]:
                times = rows[row][column]
                rows[row] = [value - times * own for value, own in zip(rows[row], rows[at])]
        at += 1
        if at == len(rows):
            break
    return at, factor


def solve(a, b):
    rows = _checked(a)
    if len(b) != len(rows):
        raise ValueError("the sizes don't fit")
    rows = [[*row, Fraction(value)] for row, value in zip(rows, b)]
    if _reduce(rows, len(a))[0] < len(a):
        raise ValueError("there is no single answer")
    return [row[-1] for row in rows]


def determinant(a):
    rows = _checked(a)
    found, factor = _reduce(rows, len(a))
    result = factor if found == len(a) else Fraction(0)
    return result.numerator if result.denominator == 1 else result


def inverse(a):
    size = len(a)
    rows = [row + [Fraction(int(x == y)) for x in range(size)] for y, row in enumerate(_checked(a))]
    if _reduce(rows, size)[0] < size:
        raise ValueError("there is no inverse")
    return [row[size:] for row in rows]


def rank(a):
    return _reduce(_checked(a, square=False), len(a[0]))[0]
