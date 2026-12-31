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
