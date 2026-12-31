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
