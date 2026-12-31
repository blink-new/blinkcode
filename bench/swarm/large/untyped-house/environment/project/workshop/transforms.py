import re
from math import cos, radians, sin

_NUMBER = r"[+-]?(?:[0-9]+(?:\.[0-9]*)?|\.[0-9]+)(?:[eE][+-]?[0-9]+)?"


def move(dx, dy):
    return (1, 0, 0, 1, dx, dy)


def scale(sx, sy=None):
    return (sx, 0, 0, sx if sy is None else sy, 0, 0)


def rotate(degrees, center=(0, 0)):
    quarter = {0: (1, 0), 90: (0, 1), 180: (-1, 0), 270: (0, -1)}.get(degrees % 360)
    c, s = quarter or (cos(radians(degrees)), sin(radians(degrees)))
    x, y = center
    return chain(move(-x, -y), (c, s, -s, c, 0, 0), move(x, y))


def chain(*transforms):
    result = (1, 0, 0, 1, 0, 0)
    for a, b, c, d, e, f in transforms:
        p, q, r, s, t, u = result
        result = (
            a * p + c * q, b * p + d * q, a * r + c * s, b * r + d * s,
            a * t + c * u + e, b * t + d * u + f,
        )
    return result


def apply(transform, points):
    a, b, c, d, e, f = transform
    return [(a * x + c * y + e, b * x + d * y + f) for x, y in points]


def inverse(transform):
    a, b, c, d, e, f = transform
    size = a * d - b * c
    if size == 0:
        raise ValueError("it can't be undone")
    return (d / size, -b / size, -c / size, a / size, (c * f - d * e) / size, (b * e - a * f) / size)


def parse(text):
    found, at = [], 0
    step = re.compile(r"[\s,]*(translate|rotate|scale|matrix)\s*\(([^()]*)\)")
    text = text.rstrip()
    while at < len(text):
        match = step.match(text, at)
        if not match:
            raise ValueError(f"not a transform: {text!r}")
        inside = match[2].strip()
        if not re.fullmatch(rf"{_NUMBER}(?:(?:\s*,\s*|\s+){_NUMBER})*", inside):
            raise ValueError(f"not a transform: {text!r}")
        numbers = [float(number) for number in re.split(r"\s*,\s*|\s+", inside)]
        found.append(_made(match[1], numbers))
        at = match.end()
    return chain(*reversed(found))


def _made(name, numbers):
    sizes = {"translate": (1, 2), "rotate": (1, 3), "scale": (1, 2), "matrix": (6,)}
    if len(numbers) not in sizes[name]:
        raise ValueError(f"{name} takes no {len(numbers)} numbers")
    if name == "translate":
        return move(numbers[0], numbers[1] if len(numbers) > 1 else 0)
    if name == "rotate":
        return rotate(numbers[0], tuple(numbers[1:]) or (0, 0))
    return scale(*numbers) if name == "scale" else tuple(numbers)
