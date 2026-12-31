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
