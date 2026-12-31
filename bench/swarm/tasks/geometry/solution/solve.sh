#!/bin/sh
# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
cat > /app/geometry/segments.py <<'END_OF_FILE'
from math import hypot


def length(a, b):
    return hypot(b[0] - a[0], b[1] - a[1])


def distance_to(point, a, b):
    dx, dy = b[0] - a[0], b[1] - a[1]
    size = dx * dx + dy * dy
    if size == 0:
        return length(point, a)
    t = max(0, min(1, ((point[0] - a[0]) * dx + (point[1] - a[1]) * dy) / size))
    return length(point, (a[0] + t * dx, a[1] + t * dy))


def _cross(o, a, b):
    return (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])


def crossing(a, b, c, d):
    r, s = (b[0] - a[0], b[1] - a[1]), (d[0] - c[0], d[1] - c[1])
    slope = r[0] * s[1] - r[1] * s[0]
    if slope == 0:
        if _cross(a, b, c) or _cross(a, b, d) or _cross(c, d, a) or _cross(c, d, b):
            return None
        low, high = max(min(a, b), min(c, d)), min(max(a, b), max(c, d))
        return (float(low[0]), float(low[1])) if tuple(low) == tuple(high) else None
    t = ((c[0] - a[0]) * s[1] - (c[1] - a[1]) * s[0]) / slope
    u = ((c[0] - a[0]) * r[1] - (c[1] - a[1]) * r[0]) / slope
    if not (0 <= t <= 1 and 0 <= u <= 1):
        return None
    return a[0] + t * r[0], a[1] + t * r[1]
END_OF_FILE
cat > /app/geometry/polygons.py <<'END_OF_FILE'
from math import hypot


def _edges(corners):
    if len(corners) < 3:
        raise ValueError("a polygon has at least three corners")
    return list(zip(corners, [*corners[1:], corners[0]]))


def _double(corners):
    return sum(a[0] * b[1] - b[0] * a[1] for a, b in _edges(corners))


def area(corners):
    return abs(_double(corners)) / 2


def perimeter(corners):
    return sum(hypot(b[0] - a[0], b[1] - a[1]) for a, b in _edges(corners))


def centroid(corners):
    double = _double(corners)
    if double == 0:
        return sum(x for x, _ in corners) / len(corners), sum(y for _, y in corners) / len(corners)
    x = y = 0
    for a, b in _edges(corners):
        cross = a[0] * b[1] - b[0] * a[1]
        x += (a[0] + b[0]) * cross
        y += (a[1] + b[1]) * cross
    return x / (3 * double), y / (3 * double)


def contains(corners, point):
    px, py = point
    inside = False
    for (ax, ay), (bx, by) in _edges(corners):
        cross = (bx - ax) * (py - ay) - (by - ay) * (px - ax)
        if cross == 0 and min(ax, bx) <= px <= max(ax, bx) and min(ay, by) <= py <= max(ay, by):
            return True
        if (ay > py) != (by > py) and px < (bx - ax) * (py - ay) / (by - ay) + ax:
            inside = not inside
    return inside


def is_convex(corners):
    _edges(corners)
    corners = [corner for at, corner in enumerate(corners) if corner != corners[at - 1]]
    if len(corners) < 3 or _double(corners) == 0:
        return False
    sign, turned = 0, 0
    count = len(corners)
    for at in range(count):
        a, b, c = corners[at - 1], corners[at], corners[(at + 1) % count]
        one, two = (b[0] - a[0], b[1] - a[1]), (c[0] - b[0], c[1] - b[1])
        cross = one[0] * two[1] - one[1] * two[0]
        if cross == 0:
            if one[0] * two[0] + one[1] * two[1] < 0:
                return False
            continue
        if sign and (cross > 0) != (sign > 0):
            return False
        sign = cross
        # Going around twice turns the same way all the time, and is no polygon.
        if (one[1] < 0 or one[1] == 0 and one[0] < 0) != (two[1] < 0 or two[1] == 0 and two[0] < 0):
            turned += 1
    return turned <= 2
END_OF_FILE
cat > /app/geometry/hulls.py <<'END_OF_FILE'
from math import hypot


def _cross(o, a, b):
    return (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])


def hull(points):
    points = sorted({tuple(point) for point in points})
    if len(points) < 3:
        return points

    def half(order):
        chain = []
        for point in order:
            while len(chain) > 1 and _cross(chain[-2], chain[-1], point) <= 0:
                chain.pop()
            chain.append(point)
        return chain[:-1]

    return half(points) + half(points[::-1])


def diameter(points):
    around = hull(points)
    if len(around) < 2:
        return 0
    count, at, best = len(around), 1, 0
    for index, a in enumerate(around):
        b = around[(index + 1) % count]
        while abs(_cross(a, b, around[(at + 1) % count])) > abs(_cross(a, b, around[at])):
            at = (at + 1) % count
        for one in (a, b):
            for other in (around[at], around[(at + 1) % count]):
                best = max(best, hypot(one[0] - other[0], one[1] - other[1]))
    return best


def smallest_box(points):
    points = list(points)
    if not points:
        raise ValueError("no points")
    xs, ys = [x for x, _ in points], [y for _, y in points]
    return min(xs), min(ys), max(xs), max(ys)
END_OF_FILE
cat > /app/geometry/circles.py <<'END_OF_FILE'
from math import acos, hypot, isclose, pi, sqrt


def overlap(a, b):
    (ax, ay, ar), (bx, by, br) = a, b
    far = hypot(bx - ax, by - ay)
    if far >= ar + br:
        return 0.0
    if far <= abs(ar - br):
        return pi * min(ar, br) ** 2
    one = acos(max(-1, min(1, (far**2 + ar**2 - br**2) / (2 * far * ar))))
    two = acos(max(-1, min(1, (far**2 + br**2 - ar**2) / (2 * far * br))))
    kite = sqrt(max(0, (-far + ar + br) * (far + ar - br) * (far - ar + br) * (far + ar + br))) / 2
    return ar**2 * one + br**2 * two - kite


def meet(a, b):
    (ax, ay, ar), (bx, by, br) = a, b
    far = hypot(bx - ax, by - ay)
    if far == 0:
        if ar == br:
            raise ValueError("the same circle twice")
        return []
    touches = isclose(far, ar + br, rel_tol=1e-12) or isclose(far, abs(ar - br), rel_tol=1e-12)
    if not touches and (far > ar + br or far < abs(ar - br)):
        return []
    along = (ar**2 - br**2 + far**2) / (2 * far)
    x, y = ax + along * (bx - ax) / far, ay + along * (by - ay) / far
    if touches:
        return [(x, y)]
    up = sqrt(max(0, ar**2 - along**2))
    dx, dy = up * (by - ay) / far, up * (bx - ax) / far
    return sorted([(x + dx, y - dy), (x - dx, y + dy)])


def around(a, b, c):
    (ax, ay), (bx, by), (cx, cy) = a, b, c
    double = 2 * (ax * (by - cy) + bx * (cy - ay) + cx * (ay - by))
    if double == 0:
        raise ValueError("the points are on a line")
    aa, bb, cc = ax**2 + ay**2, bx**2 + by**2, cx**2 + cy**2
    x = (aa * (by - cy) + bb * (cy - ay) + cc * (ay - by)) / double
    y = (aa * (cx - bx) + bb * (ax - cx) + cc * (bx - ax)) / double
    return x, y, hypot(ax - x, ay - y)


def tangents(point, circle):
    x, y, r = circle
    dx, dy = point[0] - x, point[1] - y
    far = hypot(dx, dy)
    if isclose(far, r, rel_tol=1e-12):
        return [(float(point[0]), float(point[1]))]
    if far < r:
        return []
    along, side = r * r / far**2, r * sqrt(far**2 - r * r) / far**2
    return sorted([
        (x + along * dx - side * dy, y + along * dy + side * dx),
        (x + along * dx + side * dy, y + along * dy - side * dx),
    ])
END_OF_FILE
cat > /app/geometry/transforms.py <<'END_OF_FILE'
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
END_OF_FILE
