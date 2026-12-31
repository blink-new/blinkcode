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
