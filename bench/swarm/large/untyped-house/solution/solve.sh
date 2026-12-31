#!/bin/sh
# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
cat > /app/workshop/segments.py <<'END_OF_FILE'
from math import hypot

Point = tuple[float, float]


def length(a: Point, b: Point) -> float:
    return hypot(b[0] - a[0], b[1] - a[1])


def distance_to(point: Point, a: Point, b: Point) -> float:
    dx, dy = b[0] - a[0], b[1] - a[1]
    size = dx * dx + dy * dy
    if size == 0:
        return length(point, a)
    t = max(0, min(1, ((point[0] - a[0]) * dx + (point[1] - a[1]) * dy) / size))
    return length(point, (a[0] + t * dx, a[1] + t * dy))


def _cross(o: Point, a: Point, b: Point) -> float:
    return (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])


def crossing(a: Point, b: Point, c: Point, d: Point) -> Point | None:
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
cat > /app/workshop/polygons.py <<'END_OF_FILE'
from collections.abc import Sequence
from math import hypot

Point = tuple[float, float]


def _edges(corners: Sequence[Point]) -> list[tuple[Point, Point]]:
    if len(corners) < 3:
        raise ValueError("a polygon has at least three corners")
    return list(zip(corners, [*corners[1:], corners[0]]))


def _double(corners: Sequence[Point]) -> float:
    return sum(a[0] * b[1] - b[0] * a[1] for a, b in _edges(corners))


def area(corners: Sequence[Point]) -> float:
    return abs(_double(corners)) / 2


def perimeter(corners: Sequence[Point]) -> float:
    return sum(hypot(b[0] - a[0], b[1] - a[1]) for a, b in _edges(corners))


def centroid(corners: Sequence[Point]) -> Point:
    double = _double(corners)
    if double == 0:
        return sum(x for x, _ in corners) / len(corners), sum(y for _, y in corners) / len(corners)
    x = y = 0.0
    for a, b in _edges(corners):
        cross = a[0] * b[1] - b[0] * a[1]
        x += (a[0] + b[0]) * cross
        y += (a[1] + b[1]) * cross
    return x / (3 * double), y / (3 * double)


def contains(corners: Sequence[Point], point: Point) -> bool:
    px, py = point
    inside = False
    for (ax, ay), (bx, by) in _edges(corners):
        cross = (bx - ax) * (py - ay) - (by - ay) * (px - ax)
        if cross == 0 and min(ax, bx) <= px <= max(ax, bx) and min(ay, by) <= py <= max(ay, by):
            return True
        if (ay > py) != (by > py) and px < (bx - ax) * (py - ay) / (by - ay) + ax:
            inside = not inside
    return inside


def is_convex(corners: Sequence[Point]) -> bool:
    _edges(corners)
    corners = [corner for at, corner in enumerate(corners) if corner != corners[at - 1]]
    if len(corners) < 3 or _double(corners) == 0:
        return False
    sign, turned = 0.0, 0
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
cat > /app/workshop/hulls.py <<'END_OF_FILE'
from collections.abc import Iterable
from math import hypot

Point = tuple[float, float]


def _cross(o: Point, a: Point, b: Point) -> float:
    return (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])


def hull(points: Iterable[Point]) -> list[Point]:
    points = sorted({(x, y) for x, y in points})
    if len(points) < 3:
        return points

    def half(order: list[Point]) -> list[Point]:
        chain: list[Point] = []
        for point in order:
            while len(chain) > 1 and _cross(chain[-2], chain[-1], point) <= 0:
                chain.pop()
            chain.append(point)
        return chain[:-1]

    return half(points) + half(points[::-1])


def diameter(points: Iterable[Point]) -> float:
    around = hull(points)
    if len(around) < 2:
        return 0
    count, at, best = len(around), 1, 0.0
    for index, a in enumerate(around):
        b = around[(index + 1) % count]
        while abs(_cross(a, b, around[(at + 1) % count])) > abs(_cross(a, b, around[at])):
            at = (at + 1) % count
        for one in (a, b):
            for other in (around[at], around[(at + 1) % count]):
                best = max(best, hypot(one[0] - other[0], one[1] - other[1]))
    return best


def smallest_box(points: Iterable[Point]) -> tuple[float, float, float, float]:
    points = list(points)
    if not points:
        raise ValueError("no points")
    xs, ys = [x for x, _ in points], [y for _, y in points]
    return min(xs), min(ys), max(xs), max(ys)
END_OF_FILE
cat > /app/workshop/circles.py <<'END_OF_FILE'
from math import acos, hypot, isclose, pi, sqrt

Point = tuple[float, float]
Circle = tuple[float, float, float]


def overlap(a: Circle, b: Circle) -> float:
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


def meet(a: Circle, b: Circle) -> list[Point]:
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


def around(a: Point, b: Point, c: Point) -> Circle:
    (ax, ay), (bx, by), (cx, cy) = a, b, c
    double = 2 * (ax * (by - cy) + bx * (cy - ay) + cx * (ay - by))
    if double == 0:
        raise ValueError("the points are on a line")
    aa, bb, cc = ax**2 + ay**2, bx**2 + by**2, cx**2 + cy**2
    x = (aa * (by - cy) + bb * (cy - ay) + cc * (ay - by)) / double
    y = (aa * (cx - bx) + bb * (ax - cx) + cc * (bx - ax)) / double
    return x, y, hypot(ax - x, ay - y)


def tangents(point: Point, circle: Circle) -> list[Point]:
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
cat > /app/workshop/transforms.py <<'END_OF_FILE'
import re
from collections.abc import Iterable
from math import cos, radians, sin

Point = tuple[float, float]
Transform = tuple[float, float, float, float, float, float]


_NUMBER = r"[+-]?(?:[0-9]+(?:\.[0-9]*)?|\.[0-9]+)(?:[eE][+-]?[0-9]+)?"


def move(dx: float, dy: float) -> Transform:
    return (1, 0, 0, 1, dx, dy)


def scale(sx: float, sy: float | None = None) -> Transform:
    return (sx, 0, 0, sx if sy is None else sy, 0, 0)


def rotate(degrees: float, center: Point = (0, 0)) -> Transform:
    quarters: dict[float, Point] = {0: (1, 0), 90: (0, 1), 180: (-1, 0), 270: (0, -1)}
    quarter = quarters.get(degrees % 360)
    c, s = quarter or (cos(radians(degrees)), sin(radians(degrees)))
    x, y = center
    return chain(move(-x, -y), (c, s, -s, c, 0, 0), move(x, y))


def chain(*transforms: Transform) -> Transform:
    result: Transform = (1, 0, 0, 1, 0, 0)
    for a, b, c, d, e, f in transforms:
        p, q, r, s, t, u = result
        result = (
            a * p + c * q, b * p + d * q, a * r + c * s, b * r + d * s,
            a * t + c * u + e, b * t + d * u + f,
        )
    return result


def apply(transform: Transform, points: Iterable[Point]) -> list[Point]:
    a, b, c, d, e, f = transform
    return [(a * x + c * y + e, b * x + d * y + f) for x, y in points]


def inverse(transform: Transform) -> Transform:
    a, b, c, d, e, f = transform
    size = a * d - b * c
    if size == 0:
        raise ValueError("it can't be undone")
    return (d / size, -b / size, -c / size, a / size, (c * f - d * e) / size, (b * e - a * f) / size)


def parse(text: str) -> Transform:
    found: list[Transform] = []
    at = 0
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


def _made(name: str, numbers: list[float]) -> Transform:
    sizes = {"translate": (1, 2), "rotate": (1, 3), "scale": (1, 2), "matrix": (6,)}
    if len(numbers) not in sizes[name]:
        raise ValueError(f"{name} takes no {len(numbers)} numbers")
    if name == "translate":
        return move(numbers[0], numbers[1] if len(numbers) > 1 else 0)
    if name == "rotate":
        return rotate(numbers[0], (numbers[1], numbers[2]) if len(numbers) > 1 else (0, 0))
    if name == "scale":
        return scale(*numbers)
    a, b, c, d, e, f = numbers
    return a, b, c, d, e, f
END_OF_FILE
cat > /app/workshop/order.py <<'END_OF_FILE'
import heapq
from collections.abc import Iterable, Mapping


class CircleError(ValueError):
    def __init__(self, circle: list[str]) -> None:
        super().__init__("circle: " + " -> ".join(map(str, circle)))
        self.circle = circle


def _read(needs: Mapping[str, Iterable[str]]) -> tuple[dict[str, set[str]], dict[str, list[str]]]:
    waits = {task: set(first) for task, first in needs.items()}
    for first in list(waits.values()):
        for task in first:
            waits.setdefault(task, set())
    opens: dict[str, list[str]] = {task: [] for task in waits}
    for task, first in waits.items():
        for other in first:
            opens[other].append(task)
    return waits, opens


def _circle(waits: Mapping[str, set[str]]) -> list[str]:
    node = min(waits)
    path: list[str] = []
    seen: dict[str, int] = {}
    while node not in seen:
        seen[node] = len(path)
        path.append(node)
        node = min(waits[node])
    circle = path[seen[node]:]
    at = circle.index(min(circle))
    return circle[at:] + circle[:at]


def order(needs: Mapping[str, Iterable[str]]) -> list[str]:
    waits, opens = _read(needs)
    ready = [task for task, first in waits.items() if not first]
    heapq.heapify(ready)
    done = []
    while ready:
        task = heapq.heappop(ready)
        done.append(task)
        del waits[task]
        for other in opens[task]:
            waits[other].discard(task)
            if not waits[other]:
                heapq.heappush(ready, other)
    if waits:
        raise CircleError(_circle(waits))
    return done


def stages(needs: Mapping[str, Iterable[str]]) -> list[list[str]]:
    order(needs)
    waits, opens = _read(needs)
    now = sorted(task for task, first in waits.items() if not first)
    found: list[list[str]] = []
    while now:
        found.append(now)
        after = []
        for task in now:
            for other in opens[task]:
                waits[other].discard(task)
                if not waits[other]:
                    after.append(other)
        now = sorted(after)
    return found
END_OF_FILE
cat > /app/workshop/paths.py <<'END_OF_FILE'
import heapq
from collections.abc import Mapping

Graph = Mapping[str, Mapping[str, float]]


def _check(graph: Graph, *nodes: str) -> None:
    known = set(graph)
    for around in graph.values():
        known.update(around)
        if any(weight < 0 for weight in around.values()):
            raise ValueError("a weight is negative")
    for node in nodes:
        if node not in known:
            raise KeyError(node)


def _from(graph: Graph, start: str) -> dict[str, tuple[float, int]]:
    best: dict[str, tuple[float, int]] = {}
    waiting: list[tuple[float, int, str]] = [(0, 0, start)]
    while waiting:
        far, count, node = heapq.heappop(waiting)
        if node in best:
            continue
        best[node] = (far, count)
        for other, weight in graph.get(node, {}).items():
            if other not in best:
                heapq.heappush(waiting, (far + weight, count + 1, other))
    return best


def shortest(graph: Graph, start: str, end: str) -> tuple[float, list[str]] | None:
    _check(graph, start, end)
    turned: dict[str, dict[str, float]] = {}
    for node, around in graph.items():
        for other, weight in around.items():
            turned.setdefault(other, {})[node] = weight
    # From the end backwards, so that going forwards the smallest next node is known to work.
    best = _from(turned, end)
    if start not in best:
        return None
    path = [start]
    while path[-1] != end:
        far, count = best[path[-1]]
        fits = [
            other
            for other, weight in graph[path[-1]].items()
            if other in best and best[other] == (far - weight, count - 1)
        ]
        path.append(min(fits))
    return best[start][0], path


def distances(graph: Graph, start: str) -> dict[str, float]:
    _check(graph, start)
    return {node: far for node, (far, _) in _from(graph, start).items()}


def steps(graph: Graph, start: str) -> dict[str, int]:
    _check(graph, start)
    plain = {node: dict.fromkeys(around, 1) for node, around in graph.items()}
    return {node: count for node, (_, count) in _from(plain, start).items()}
END_OF_FILE
cat > /app/workshop/groups.py <<'END_OF_FILE'
from collections.abc import Iterable, Iterator, Mapping

Edge = tuple[str, str]


def _sorted(groups: Iterable[Iterable[str]]) -> list[list[str]]:
    return sorted((sorted(group) for group in groups), key=lambda group: (-len(group), group[0]))


def _around(edges: Iterable[Edge], nodes: Iterable[str] = ()) -> dict[str, list[tuple[str, int]]]:
    around: dict[str, list[tuple[str, int]]] = {node: [] for node in nodes}
    for index, (a, b) in enumerate(edges):
        around.setdefault(a, []).append((b, index))
        around.setdefault(b, []).append((a, index))
    return around


def components(edges: Iterable[Edge], nodes: Iterable[str] = ()) -> list[list[str]]:
    around = _around(edges, nodes)
    seen: set[str] = set()
    groups: list[list[str]] = []
    for start in around:
        if start in seen:
            continue
        seen.add(start)
        group = [start]
        for node in group:
            for other, _ in around[node]:
                if other not in seen:
                    seen.add(other)
                    group.append(other)
        groups.append(group)
    return _sorted(groups)


def strong(graph: Mapping[str, Iterable[str]]) -> list[list[str]]:
    ahead = {node: list(around) for node, around in graph.items()}
    for around in list(ahead.values()):
        for node in around:
            ahead.setdefault(node, [])
    behind: dict[str, list[str]] = {node: [] for node in ahead}
    for node, around in ahead.items():
        for other in around:
            behind[other].append(node)
    seen: set[str] = set()
    ended: list[str] = []
    for start in ahead:
        if start in seen:
            continue
        seen.add(start)
        stack = [(start, iter(ahead[start]))]
        while stack:
            node, rest = stack[-1]
            ahead_of = next((other for other in rest if other not in seen), None)
            if ahead_of is None:
                ended.append(node)
                stack.pop()
            else:
                seen.add(ahead_of)
                stack.append((ahead_of, iter(ahead[ahead_of])))
    placed: set[str] = set()
    groups: list[list[str]] = []
    for start in reversed(ended):
        if start in placed:
            continue
        placed.add(start)
        group = [start]
        for node in group:
            for other in behind[node]:
                if other not in placed:
                    placed.add(other)
                    group.append(other)
        groups.append(group)
    return _sorted(groups)


def bridges(edges: Iterable[Edge]) -> list[Edge]:
    edges = list(edges)
    around = _around(edges)
    when: dict[str, int] = {}
    low: dict[str, int] = {}
    found: list[Edge] = []
    for start in around:
        if start in when:
            continue
        when[start] = low[start] = len(when)
        stack: list[tuple[str, int | None, Iterator[tuple[str, int]]]] = [(start, None, iter(around[start]))]
        while stack:
            node, came, rest = stack[-1]
            step = next(rest, None)
            if step is None:
                stack.pop()
                if stack:
                    before = stack[-1][0]
                    low[before] = min(low[before], low[node])
                    if low[node] > when[before]:
                        assert came is not None
                        a, b = sorted(edges[came])
                        found.append((a, b))
                continue
            other, index = step
            if index == came:
                continue
            if other in when:
                low[node] = min(low[node], when[other])
            else:
                when[other] = low[other] = len(when)
                stack.append((other, index, iter(around[other])))
    return sorted(found)
END_OF_FILE
cat > /app/workshop/trees.py <<'END_OF_FILE'
from collections.abc import Iterable, Mapping

Edge = tuple[str, str, float]


def cheapest_tree(edges: Iterable[Edge]) -> tuple[float, list[Edge]]:
    leader: dict[str, str] = {}

    def lead(node: str) -> str:
        leader.setdefault(node, node)
        while leader[node] != node:
            leader[node] = leader[leader[node]]
            node = leader[node]
        return node

    kept = []
    for edge in sorted(edges, key=lambda edge: edge[2]):
        a, b = lead(edge[0]), lead(edge[1])
        if a != b:
            leader[a] = b
            kept.append(edge)
    return sum(edge[2] for edge in kept), kept


def parents(tree: Mapping[str, Iterable[str]], root: str) -> dict[str, str | None]:
    found: dict[str, str | None] = {root: None}
    waiting = [root]
    for node in waiting:
        for child in tree.get(node, []):
            if child in found:
                raise ValueError(f"{child!r} is reached twice")
            found[child] = node
            waiting.append(child)
    return found


def depths(tree: Mapping[str, Iterable[str]], root: str) -> dict[str, int]:
    found: dict[str, int] = {}
    for node, parent in parents(tree, root).items():
        found[node] = 0 if parent is None else found[parent] + 1
    return found


def common(tree: Mapping[str, Iterable[str]], root: str, a: str, b: str) -> str:
    above = parents(tree, root)
    for node in (a, b):
        if node not in above:
            raise KeyError(node)
    over: set[str] = set()
    at: str | None = a
    while at is not None:
        over.add(at)
        at = above[at]
    at = b
    while at is not None and at not in over:
        at = above[at]
    return root if at is None else at
END_OF_FILE
cat > /app/workshop/matching.py <<'END_OF_FILE'
from collections import deque
from collections.abc import Iterable, Mapping


def pair(likes: Mapping[str, Iterable[str]]) -> dict[str, str]:
    taken: dict[str, str] = {}
    for start in likes:
        # The shortest chain of people who would change their thing for another one.
        came: dict[str, str] = {}
        waiting, end = deque([start]), None
        while waiting and end is None:
            person = waiting.popleft()
            for thing in likes[person]:
                if thing in came:
                    continue
                came[thing] = person
                if thing not in taken:
                    end = thing
                    break
                waiting.append(taken[thing])
        while end is not None:
            person = came[end]
            before = next((thing for thing, owner in taken.items() if owner == person), None)
            taken[end] = person
            if before is not None:
                del taken[before]
            end = before
    return {person: thing for thing, person in taken.items()}


def two_sides(edges: Iterable[tuple[str, str]]) -> tuple[list[str], list[str]] | None:
    around: dict[str, list[str]] = {}
    for a, b in edges:
        around.setdefault(a, []).append(b)
        around.setdefault(b, []).append(a)
    side: dict[str, int] = {}
    for start in sorted(around):
        if start in side:
            continue
        side[start], waiting = 0, [start]
        for node in waiting:
            for other in around[node]:
                if other not in side:
                    side[other] = 1 - side[node]
                    waiting.append(other)
                elif side[other] == side[node]:
                    return None
    one, two = (sorted(node for node in side if side[node] == which) for which in (0, 1))
    return one, two


def flow(edges: Iterable[tuple[str, str, int]], source: str, sink: str) -> int:
    if source == sink:
        raise ValueError("source and sink are the same")
    left: dict[str, dict[str, int]] = {source: {}, sink: {}}
    for a, b, capacity in edges:
        left.setdefault(a, {})
        left.setdefault(b, {})
        left[a][b] = left[a].get(b, 0) + capacity
        left[b].setdefault(a, 0)
    total = 0
    while True:
        came: dict[str, str | None] = {source: None}
        waiting = deque([source])
        while waiting and sink not in came:
            node = waiting.popleft()
            for other, room in left[node].items():
                if room > 0 and other not in came:
                    came[other] = node
                    waiting.append(other)
        if sink not in came:
            return total
        path, node = [], sink
        while (before := came[node]) is not None:
            path.append((before, node))
            node = before
        most = min(left[a][b] for a, b in path)
        for a, b in path:
            left[a][b] -= most
            left[b][a] += most
        total += most
END_OF_FILE
cat > /app/workshop/ranking.py <<'END_OF_FILE'
from collections import deque
from collections.abc import Iterable, Mapping, Sequence


def _nodes(links: Mapping[str, Iterable[str]]) -> list[str]:
    return list(dict.fromkeys([*links, *(node for around in links.values() for node in around)]))


def rank(links: Mapping[str, Sequence[str]], damping: float = 0.85, rounds: int = 100) -> dict[str, float]:
    nodes = _nodes(links)
    if not nodes:
        return {}
    count = len(nodes)
    now = dict.fromkeys(nodes, 1 / count)
    for _ in range(rounds):
        lost = sum(share for node, share in now.items() if not links.get(node))
        after = dict.fromkeys(nodes, (1 - damping + damping * lost) / count)
        for node, around in links.items():
            for other in around:
                after[other] += damping * now[node] / len(around)
        now = after
    return now


def reach(links: Mapping[str, Iterable[str]], start: str, most: int | None = None) -> set[str]:
    seen, edge, step = {start}, [start], 0
    while edge and (most is None or step < most):
        step += 1
        after = []
        for node in edge:
            for other in links.get(node, []):
                if other not in seen:
                    seen.add(other)
                    after.append(other)
        edge = after
    return seen


def between(edges: Iterable[tuple[str, str]]) -> dict[str, float]:
    around: dict[str, set[str]] = {}
    for a, b in edges:
        around.setdefault(a, set())
        around.setdefault(b, set())
        if a != b:
            around[a].add(b)
            around[b].add(a)
    result = dict.fromkeys(around, 0.0)
    for start in around:
        far, ways = {start: 0}, {start: 1}
        before: dict[str, list[str]] = {start: []}
        order: list[str] = []
        waiting = deque([start])
        while waiting:
            node = waiting.popleft()
            order.append(node)
            for other in around[node]:
                if other not in far:
                    far[other], ways[other], before[other] = far[node] + 1, 0, []
                    waiting.append(other)
                if far[other] == far[node] + 1:
                    ways[other] += ways[node]
                    before[other].append(node)
        share = dict.fromkeys(order, 0.0)
        for node in reversed(order):
            for earlier in before[node]:
                share[earlier] += ways[earlier] / ways[node] * (1 + share[node])
            if node != start:
                result[node] += share[node] / 2
    return result
END_OF_FILE
cat > /app/workshop/basics.py <<'END_OF_FILE'
from collections.abc import Sequence

Matrix = Sequence[Sequence[int]]


def _size(a: Matrix) -> tuple[int, int]:
    if not a or not a[0] or any(len(row) != len(a[0]) for row in a):
        raise ValueError("not a matrix")
    return len(a), len(a[0])


def multiply(a: Matrix, b: Matrix) -> list[list[int]]:
    if _size(a)[1] != _size(b)[0]:
        raise ValueError("the sizes don't fit")
    columns = list(zip(*b))
    return [[sum(x * y for x, y in zip(row, column)) for column in columns] for row in a]


def transpose(a: Matrix) -> list[list[int]]:
    _size(a)
    return [list(column) for column in zip(*a)]


def add(a: Matrix, b: Matrix) -> list[list[int]]:
    if _size(a) != _size(b):
        raise ValueError("the sizes don't fit")
    return [[x + y for x, y in zip(one, two)] for one, two in zip(a, b)]


def identity(size: int) -> list[list[int]]:
    if size < 1:
        raise ValueError("no such size")
    return [[int(x == y) for x in range(size)] for y in range(size)]


def power(a: Matrix, n: int) -> list[list[int]]:
    rows, columns = _size(a)
    if rows != columns or n < 0:
        raise ValueError("no such power")
    result = identity(rows)
    while n:
        if n & 1:
            result = multiply(result, a)
        n >>= 1
        if n:
            a = multiply(a, a)
    return result


def turn(a: Matrix, times: int = 1) -> list[list[int]]:
    _size(a)
    turned = [list(row) for row in a]
    for _ in range(times % 4):
        turned = [list(column) for column in zip(*turned[::-1])]
    return turned


def spiral(a: Matrix) -> list[int]:
    _size(a)
    left, out = [list(row) for row in a], list[int]()
    while left:
        out += left.pop(0)
        left = [list(column) for column in zip(*left)][::-1]
    return out
END_OF_FILE
cat > /app/workshop/solving.py <<'END_OF_FILE'
from collections.abc import Sequence
from fractions import Fraction

Number = int | Fraction
Matrix = Sequence[Sequence[Number]]


def _checked(a: Matrix, square: bool = True) -> list[list[Fraction]]:
    if not a or not a[0] or any(len(row) != len(a[0]) for row in a) or square and len(a) != len(a[0]):
        raise ValueError("the sizes don't fit")
    return [[Fraction(value) for value in row] for row in a]


def _reduce(rows: list[list[Fraction]], columns: int) -> tuple[int, Fraction]:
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


def solve(a: Matrix, b: Sequence[Number]) -> list[Fraction]:
    rows = _checked(a)
    if len(b) != len(rows):
        raise ValueError("the sizes don't fit")
    rows = [[*row, Fraction(value)] for row, value in zip(rows, b)]
    if _reduce(rows, len(a))[0] < len(a):
        raise ValueError("there is no single answer")
    return [row[-1] for row in rows]


def determinant(a: Matrix) -> Number:
    rows = _checked(a)
    found, factor = _reduce(rows, len(a))
    result = factor if found == len(a) else Fraction(0)
    return result.numerator if result.denominator == 1 else result


def inverse(a: Matrix) -> list[list[Fraction]]:
    size = len(a)
    rows = [row + [Fraction(int(x == y)) for x in range(size)] for y, row in enumerate(_checked(a))]
    if _reduce(rows, size)[0] < size:
        raise ValueError("there is no inverse")
    return [row[size:] for row in rows]


def rank(a: Matrix) -> int:
    return _reduce(_checked(a, square=False), len(a[0]))[0]
END_OF_FILE
cat > /app/workshop/grids.py <<'END_OF_FILE'
from collections.abc import Callable, Sequence

Place = tuple[int, int]


def _checked(grid: Sequence[str]) -> tuple[int, int]:
    if not grid or not grid[0] or any(len(row) != len(grid[0]) for row in grid):
        raise ValueError("not a grid")
    return len(grid), len(grid[0])


def _around(grid: Sequence[str], start: Place, fits: Callable[[str], bool]) -> dict[Place, int]:
    rows, columns = _checked(grid)
    seen, waiting = {start: 0}, [start]
    for row, column in waiting:
        for place in ((row - 1, column), (row + 1, column), (row, column - 1), (row, column + 1)):
            if 0 <= place[0] < rows and 0 <= place[1] < columns and place not in seen:
                if fits(grid[place[0]][place[1]]):
                    seen[place] = seen[row, column] + 1
                    waiting.append(place)
    return seen


def islands(grid: Sequence[str], land: str = "#") -> list[int]:
    rows, columns = _checked(grid)
    seen: set[Place] = set()
    sizes: list[int] = []
    for place in ((row, column) for row in range(rows) for column in range(columns)):
        if place not in seen and grid[place[0]][place[1]] == land:
            piece = _around(grid, place, lambda sign: sign == land)
            seen.update(piece)
            sizes.append(len(piece))
    return sorted(sizes, reverse=True)


def path_length(grid: Sequence[str], wall: str = "#") -> int | None:
    _checked(grid)
    ends: list[Place] = []
    for wanted in "SE":
        places = [(at, row.index(wanted)) for at, row in enumerate(grid) if wanted in row]
        if len(places) != 1 or grid[places[0][0]].count(wanted) != 1:
            raise ValueError(f"there must be one {wanted}")
        ends += places
    return _around(grid, ends[0], lambda sign: sign != wall).get(ends[1])


def life(grid: Sequence[str], rounds: int = 1) -> list[str]:
    rows, columns = _checked(grid)
    for _ in range(rounds):
        alive = {(y, x) for y in range(rows) for x in range(columns) if grid[y][x] == "#"}

        def next_sign(y: int, x: int) -> str:
            near = sum((y + dy, x + dx) in alive for dy in (-1, 0, 1) for dx in (-1, 0, 1) if dy or dx)
            return "#" if near == 3 or near == 2 and (y, x) in alive else "."

        grid = ["".join(next_sign(y, x) for x in range(columns)) for y in range(rows)]
    return list(grid)


def fill(grid: Sequence[str], row: int, column: int, sign: str) -> list[str]:
    rows, columns = _checked(grid)
    if not (0 <= row < rows and 0 <= column < columns):
        raise IndexError("outside the grid")
    old = grid[row][column]
    piece = _around(grid, (row, column), lambda other: other == old)
    return ["".join(sign if (y, x) in piece else grid[y][x] for x in range(columns)) for y in range(rows)]
END_OF_FILE
cat > /app/workshop/sums.py <<'END_OF_FILE'
from collections.abc import Sequence

Matrix = Sequence[Sequence[float]]


def _checked(a: Matrix) -> tuple[int, int]:
    if not a or not a[0] or any(len(row) != len(a[0]) for row in a):
        raise ValueError("not a matrix")
    return len(a), len(a[0])


class Sums:
    def __init__(self, a: Matrix) -> None:
        self._rows, self._columns = _checked(a)
        self._sums: list[list[float]] = [[0.0] * (self._columns + 1)]
        for row in a:
            above, line, now = self._sums[-1], [0.0], 0.0
            for at, value in enumerate(row, 1):
                now += value
                line.append(above[at] + now)
            self._sums.append(line)

    def total(self, top: int, left: int, bottom: int, right: int) -> float:
        if not (0 <= top <= bottom < self._rows and 0 <= left <= right < self._columns):
            raise IndexError("no such rectangle")
        s = self._sums
        return s[bottom + 1][right + 1] - s[top][right + 1] - s[bottom + 1][left] + s[top][left]


def largest(a: Matrix) -> tuple[float, tuple[int, int, int, int]]:
    rows, columns = _checked(a)
    best: tuple[float, tuple[int, int, int, int]] | None = None
    for top in range(rows):
        line = [0.0] * columns
        for bottom in range(top, rows):
            line = [value + more for value, more in zip(line, a[bottom])]
            now, left = 0.0, 0
            for right, value in enumerate(line):
                # A start with a sum of 0 behind it is kept, so that the smallest corner wins.
                if now < 0 or right == 0:
                    now, left = value, right
                else:
                    now += value
                found = (-now, (top, left, bottom, right))
                if best is None or found < best:
                    best = found
    assert best is not None
    return -best[0], best[1]


def row_with_most(a: Matrix) -> int:
    _checked(a)
    sums = [sum(row) for row in a]
    return sums.index(max(sums))
END_OF_FILE
cat > /app/workshop/squares.py <<'END_OF_FILE'
from collections.abc import Hashable, Sequence


def is_magic(a: Sequence[Sequence[int]]) -> bool:
    size = len(a)
    if any(len(row) != size for row in a) or sorted(x for row in a for x in row) != list(range(1, size * size + 1)):
        return False
    lines = [*a, *zip(*a), [a[at][at] for at in range(size)], [a[at][-1 - at] for at in range(size)]]
    return size > 0 and len({sum(line) for line in lines}) == 1


def _odd(size: int) -> list[list[int]]:
    a, row, column = [[0] * size for _ in range(size)], 0, size // 2
    for number in range(1, size * size + 1):
        a[row][column] = number
        up, right = (row - 1) % size, (column + 1) % size
        row, column = (up, right) if not a[up][right] else ((row + 1) % size, column)
    return a


def magic(size: int) -> list[list[int]]:
    if size < 1 or size == 2:
        raise ValueError("there is none of this size")
    if size % 2:
        return _odd(size)
    if size % 4 == 0:
        most = size * size + 1
        return [
            [
                most - (y * size + x + 1) if (y % 4 in (0, 3)) == (x % 4 in (0, 3)) else y * size + x + 1
                for x in range(size)
            ]
            for y in range(size)
        ]
    half = size // 2
    small, step, quarter = _odd(half), half * half, (size - 2) // 4
    a = [[0] * size for _ in range(size)]
    for y in range(half):
        for x in range(half):
            a[y][x], a[y + half][x + half] = small[y][x], small[y][x] + step
            a[y][x + half], a[y + half][x] = small[y][x] + 2 * step, small[y][x] + 3 * step
    for y in range(half):
        left = range(1, quarter + 1) if y == half // 2 else range(quarter)
        for x in [*left, *range(size - quarter + 1, size)]:
            a[y][x], a[y + half][x] = a[y + half][x], a[y][x]
    return a


def is_latin(a: Sequence[Sequence[Hashable]]) -> bool:
    size = len(a)
    if not size or any(len(row) != size for row in a):
        return False
    wanted = set(a[0])
    return len(wanted) == size and all(set(line) == wanted for line in [*a, *zip(*a)])


def solve_sudoku(rows: Sequence[str]) -> list[str] | None:
    if len(rows) != 9 or any(len(row) != 9 or set(row) - set("0123456789.") for row in rows):
        raise ValueError("not a sudoku")
    cells = [[0 if sign in "0." else int(sign) for sign in row] for row in rows]
    used: dict[tuple[str, int], set[int]] = {(kind, at): set() for kind in "rcb" for at in range(9)}

    def groups(y: int, x: int) -> tuple[set[int], set[int], set[int]]:
        return used["r", y], used["c", x], used["b", y // 3 * 3 + x // 3]

    for y in range(9):
        for x in range(9):
            if cells[y][x]:
                if any(cells[y][x] in group for group in groups(y, x)):
                    return None
                for group in groups(y, x):
                    group.add(cells[y][x])

    def go() -> bool:
        best: tuple[int, int, set[int]] | None = None
        for y in range(9):
            for x in range(9):
                if not cells[y][x]:
                    fits = set(range(1, 10)).difference(*groups(y, x))
                    if best is None or len(fits) < len(best[2]):
                        best = (y, x, fits)
        if best is None:
            return True
        y, x, fits = best
        for digit in fits:
            cells[y][x] = digit
            for group in groups(y, x):
                group.add(digit)
            if go():
                return True
            for group in groups(y, x):
                group.discard(digit)
        cells[y][x] = 0
        return False

    return ["".join(map(str, row)) for row in cells] if go() else None
END_OF_FILE
cat > /app/workshop/units.py <<'END_OF_FILE'
import re
from fractions import Fraction

_KINDS = {
    "length": {
        "mm": "0.001", "cm": "0.01", "m": "1", "km": "1000", "in": "0.0254", "ft": "0.3048", "yd": "0.9144",
        "mi": "1609.344",
    },
    "weight": {
        "mg": "0.001", "g": "1", "kg": "1000", "t": "1000000", "oz": "28.349523125", "lb": "453.59237",
    },
    "length3": {
        "ml": "0.000001", "cl": "0.00001", "dl": "0.0001", "l": "0.001", "gal": "0.003785411784",
        "qt": "0.000946352946", "pt": "0.000473176473", "cup": "0.0002365882365",
        "tbsp": "0.00001478676478125", "tsp": "0.00000492892159375",
    },
    "time": {"s": "1", "min": "60", "h": "3600", "d": "86400"},
}
_ROWS = [["mm", "cm", "m", "km"], ["mg", "g", "kg", "t"], ["ml", "l"], ["s", "min", "h", "d"]]


def _unit(name: str) -> tuple[str, Fraction]:
    top, slash, below = name.partition("/")
    if slash:
        (kind, size), (over, time) = _unit(top), _unit(below)
        if over != "time" or kind == "time" or "/" in below:
            raise ValueError(f"unknown unit {name!r}")
        return f"{kind}/time", size / time
    for kind, units in _KINDS.items():
        if name in units:
            return kind, Fraction(units[name])
    found = re.fullmatch(r"([a-z]+)([23])", name)
    if found and found[1] in _KINDS["length"]:
        return f"length{found[2]}", Fraction(_KINDS["length"][found[1]]) ** int(found[2])
    raise ValueError(f"unknown unit {name!r}")


def convert(value: int | Fraction | str, unit: str, to: str) -> Fraction:
    if isinstance(value, float):
        raise TypeError("a float isn't exact")
    amount = Fraction(value)
    if unit in ("C", "F", "K") and to in ("C", "F", "K"):
        kelvin = {"C": amount + Fraction("273.15"), "F": (amount + Fraction("459.67")) * 5 / 9, "K": amount}[unit]
        if kelvin < 0:
            raise ValueError("nothing is that cold")
        return {"C": kelvin - Fraction("273.15"), "F": kelvin * 9 / 5 - Fraction("459.67"), "K": kelvin}[to]
    (kind, size), (other, target) = _unit(unit), _unit(to)
    if kind != other:
        raise ValueError(f"{unit} can't become {to}")
    return amount * size / target


def simplest(value: int | Fraction | str, unit: str) -> tuple[Fraction, str]:
    row = next((row for row in _ROWS if unit in row), None)
    if row is None:
        raise ValueError(f"{unit} is in no row")
    for name in reversed(row):
        found = convert(value, unit, name)
        if abs(found) >= 1:
            return found, name
    return convert(value, unit, row[0]), row[0]
END_OF_FILE
cat > /app/workshop/amounts.py <<'END_OF_FILE'
import re
from fractions import Fraction

_SIGNS = {
    "⅛": Fraction(1, 8), "¼": Fraction(1, 4), "⅓": Fraction(1, 3), "⅜": Fraction(3, 8), "½": Fraction(1, 2),
    "⅝": Fraction(5, 8), "⅔": Fraction(2, 3), "¾": Fraction(3, 4), "⅞": Fraction(7, 8),
}
_ONE = rf"(?:[0-9]+\s+[0-9]+/[0-9]+|[0-9]+/[0-9]+|[0-9]+\s?[{''.join(_SIGNS)}]|[{''.join(_SIGNS)}]|[0-9]+\.[0-9]+|[0-9]+)"
_AMOUNT = re.compile(rf"({_ONE})(?:\s*(?:[-–]|\bto\b)\s*({_ONE}))?(?![0-9/.]*[0-9/])\s*(.*)", re.DOTALL)


def _number(text: str) -> Fraction:
    total = Fraction(0)
    for part in re.findall(rf"[0-9]+/[0-9]+|[0-9.]+|[{''.join(_SIGNS)}]", text):
        if part in _SIGNS:
            total += _SIGNS[part]
        elif re.search(r"/0+$", part):
            raise ValueError(f"{part} is no number")
        else:
            total += Fraction(part)
    return total


def parse(text: str) -> tuple[Fraction | None, Fraction | None, str]:
    text = text.strip()
    found = _AMOUNT.fullmatch(text)
    if not found:
        if re.match(rf"[0-9{''.join(_SIGNS)}]", text):
            raise ValueError(f"can't read {text!r}")
        return None, None, text
    low = _number(found[1])
    high = _number(found[2]) if found[2] else low
    if high < low:
        raise ValueError(f"the range goes down: {text!r}")
    return low, high, found[3].strip()


def show(value: int | Fraction) -> str:
    value = Fraction(value)
    if value < 0:
        raise ValueError("there is no amount below zero")
    if value >= 10:
        return str((2 * value + 1) // 2)
    whole, rest = divmod(value, 1)
    choices = [(Fraction(0), ""), *((part, sign) for sign, part in _SIGNS.items()), (Fraction(1), "up")]
    if whole == 0 and rest:
        choices = choices[1:]
    part, sign = min(choices, key=lambda choice: (abs(choice[0] - rest), -choice[0]))
    if sign == "up":
        whole, sign = whole + 1, ""
    return f"{whole or ''}{sign}" if sign else str(whole)


def show_range(low: int | Fraction, high: int | Fraction) -> str:
    one, two = show(low), show(high)
    return one if one == two else f"{one}–{two}"
END_OF_FILE
cat > /app/workshop/scaling.py <<'END_OF_FILE'
from __future__ import annotations

from collections.abc import Iterable
from fractions import Fraction
from math import ceil

Line = tuple[Fraction | None, str | None, str]


class Recipe:
    def __init__(self, title: str, serves: int, lines: Iterable[tuple[int | Fraction | None, str | None, str]]) -> None:
        if serves < 1:
            raise ValueError("a recipe serves somebody")
        self.title, self.serves = title, serves
        self.lines: list[Line] = [
            (None if amount is None else Fraction(amount), unit, name) for amount, unit, name in lines
        ]

    def scale(self, serves: int) -> Recipe:
        if serves < 1:
            raise ValueError("a recipe serves somebody")
        times = Fraction(serves) / self.serves
        lines: list[Line] = []
        for amount, unit, name in self.lines:
            if amount is not None and unit != "pinch" and not name.lower().startswith("to taste"):
                amount *= times
                if unit is None:
                    amount = Fraction(ceil(amount * 2), 2)
            lines.append((amount, unit, name))
        return Recipe(self.title, serves, lines)

    def add(self, other: Recipe) -> Recipe:
        if other.serves != self.serves:
            raise ValueError("they serve another number of people")
        return Recipe(f"{self.title} and {other.title}", self.serves, _joined([*self.lines, *other.lines]))

    def total(self, name: str) -> dict[str | None, Fraction]:
        found: dict[str | None, Fraction] = {}
        for amount, unit, other in self.lines:
            if other.lower() == name.lower() and amount is not None:
                found[unit] = found.get(unit, 0) + amount
        return found


def _joined(lines: Iterable[Line]) -> list[Line]:
    found: dict[tuple[str, str | None, bool], Line] = {}
    for amount, unit, name in lines:
        key = (name.lower(), unit, amount is None)
        if key in found and amount is not None:
            before = found[key][0] or Fraction(0)
            found[key] = (before + amount, unit, found[key][2])
        else:
            found.setdefault(key, (amount, unit, name))
    return list(found.values())


def shopping(recipes: Iterable[Recipe]) -> list[Line]:
    lines = _joined([line for recipe in recipes for line in recipe.lines])
    counted = {name.lower() for amount, _, name in lines if amount is not None}
    wanted: list[Line] = [
        (Fraction(ceil(amount)) if amount is not None and unit is None else amount, unit, name)
        for amount, unit, name in lines
        if amount is not None or name.lower() not in counted
    ]
    return sorted(wanted, key=lambda line: (line[2].lower(), line[1] is not None, line[1] or ""))
END_OF_FILE
cat > /app/workshop/nutrition.py <<'END_OF_FILE'
from collections.abc import Mapping
from fractions import Fraction
from math import floor

Number = int | Fraction
Limit = int | Fraction | str | None


def nutrition(items: Mapping[str, Number], foods: Mapping[str, Mapping[str, int | str]]) -> dict[str, Fraction]:
    for name, grams in items.items():
        if name not in foods or grams < 0:
            raise ValueError(f"{name} can't be counted")
    names = dict.fromkeys(value for name in items for value in foods[name])
    return {
        value: sum((Fraction(grams) * Fraction(foods[name].get(value, 0)) / 100 for name, grams in items.items()), Fraction(0))
        for value in names
    }


def per_portion(sums: Mapping[str, Number], portions: int) -> dict[str, Fraction]:
    if portions <= 0:
        raise ValueError("there must be a portion")
    return {name: Fraction(value) / portions for name, value in sums.items()}


def _short(value: Number) -> str:
    if 0 < value < Fraction(1, 20):
        return "<0.1"
    whole, tenth = divmod(floor(value * 10 + Fraction(1, 2)), 10)
    return f"{whole}.{tenth}" if tenth else str(whole)


def label(sums: Mapping[str, Number]) -> list[str]:
    lines = [f"kcal {floor(sums['kcal'] + Fraction(1, 2))}"] if "kcal" in sums else []
    return lines + [f"{name} {_short(sums[name])} g" for name in sorted(sums) if name != "kcal"]


def energy(sums: Mapping[str, Number]) -> Number:
    return sum(sums.get(name, 0) * kcal for name, kcal in {"protein": 4, "carbs": 4, "fat": 9, "fibre": 2}.items())


def fits(sums: Mapping[str, Number], limits: Mapping[str, tuple[Limit, Limit]]) -> list[str]:
    found = []
    for name, (least, most) in sorted(limits.items()):
        value = Fraction(sums.get(name, 0))
        if least is not None and value < Fraction(least):
            found.append(f"{name} is {_short(Fraction(least) - value)} below {least}")
        if most is not None and value > Fraction(most):
            found.append(f"{name} is {_short(value - Fraction(most))} above {most}")
    return found
END_OF_FILE
cat > /app/workshop/timers.py <<'END_OF_FILE'
import re
from collections.abc import Mapping, Sequence
from fractions import Fraction

_UNITS = r"(seconds?|secs?|minutes?|mins?|hours?|hrs?|h)\b"
_NUMBER = r"(?:[0-9]+\s+[0-9]+/[0-9]+|[0-9]+/[0-9]+|[0-9]+(?:\.[0-9]+)?|\bhalf\s+an?\b|\ban?\b)"
_TIME = re.compile(rf"({_NUMBER})(?:\s*(?:-|–|\bto\b)\s*({_NUMBER}))?\s*{_UNITS}", re.IGNORECASE)


def _number(text: str) -> Fraction:
    text = text.lower()
    if text.startswith("half"):
        return Fraction(1, 2)
    return Fraction(1) if text in ("a", "an") else sum(map(Fraction, text.split()), Fraction(0))


def parse_times(text: str) -> list[tuple[Fraction, Fraction]]:
    found: list[tuple[Fraction, Fraction]] = []
    last: int | None = None
    before = 0
    for match in _TIME.finditer(text):
        size = {"s": 1, "m": 60, "h": 3600}[match[3][0].lower()]
        low = _number(match[1]) * size
        high = _number(match[2]) * size if match[2] else low
        between = text[last:match.start()] if last is not None else ""
        if last is not None and size < before and re.fullmatch(r"\s+(?:and\s+)?", between):
            found[-1] = (found[-1][0] + low, found[-1][1] + high)
        else:
            found.append((low, high))
        last, before = match.end(), size
    return found


def schedule(dishes: Mapping[str, Sequence[tuple[str, int, bool]]], ready: int) -> dict[str, list[tuple[str, int, int]]]:
    busy: list[tuple[int, int]] = []
    plans: dict[str, list[tuple[str, int, int]]] = {}
    for dish, steps in dishes.items():
        end = ready
        plan: list[tuple[str, int, int]] = []
        for name, seconds, needs_hands in reversed(steps):
            if seconds < 0:
                raise ValueError(f"{name} takes no time")
            start = end - seconds
            if needs_hands and seconds:
                # From the latest one on: a step before it may still be in the way.
                for from_, to in sorted(busy, reverse=True):
                    if from_ < start + seconds and start < to:
                        start = from_ - seconds
                busy.append((start, start + seconds))
            plan.append((name, start, start + seconds))
            end = start
        plans[dish] = plan[::-1]
    return plans
END_OF_FILE
cat > /app/workshop/rooms.py <<'END_OF_FILE'
import heapq
from collections.abc import Iterable, Mapping

Span = tuple[int, int]


def _check(spans: Iterable[Span]) -> None:
    if any(start >= end for start, end in spans):
        raise ValueError("a span must end after it starts")


def fits(spans: Iterable[Span]) -> bool:
    spans = sorted(spans)
    _check(spans)
    return all(one[1] <= two[0] for one, two in zip(spans, spans[1:]))


def rooms(meetings: Mapping[str, Span]) -> dict[str, int]:
    _check(meetings.values())
    found: dict[str, int] = {}
    taken: list[tuple[int, int]] = []
    empty: list[int] = []
    count = 0
    for name, (start, end) in sorted(meetings.items(), key=lambda item: (item[1][0], item[0])):
        while taken and taken[0][0] <= start:
            heapq.heappush(empty, heapq.heappop(taken)[1])
        if empty:
            room = heapq.heappop(empty)
        else:
            room, count = count, count + 1
        found[name] = room
        heapq.heappush(taken, (end, room))
    return found


def most_meetings(meetings: Mapping[str, Span]) -> list[str]:
    _check(meetings.values())
    chosen: list[str] = []
    last: int | None = None
    for name, (start, end) in sorted(meetings.items(), key=lambda item: (item[1][1], item[0])):
        if last is None or start >= last:
            chosen.append(name)
            last = end
    return chosen


def free(busy: Mapping[str, Iterable[Span]], day: Span, length: int) -> list[Span]:
    spans = sorted(span for own in busy.values() for span in own)
    _check([*spans, day])
    found: list[Span] = []
    at = day[0]
    for start, end in [*spans, (day[1], day[1])]:
        start = min(start, day[1])
        if start - at >= length and start > at:
            found.append((at, start))
        at = max(at, end)
    return found
END_OF_FILE
cat > /app/workshop/cron.py <<'END_OF_FILE'
from datetime import datetime, timedelta

Numbers = tuple[int, ...]


_MONTHS = "jan feb mar apr may jun jul aug sep oct nov dec".split()
_DAYS = "sun mon tue wed thu fri sat".split()
_SHORT = {
    "@hourly": "0 * * * *", "@daily": "0 0 * * *", "@weekly": "0 0 * * 0", "@monthly": "0 0 1 * *",
    "@yearly": "0 0 1 1 *",
}
_FIELDS: list[tuple[int, int, list[str]]] = [(0, 59, []), (0, 23, []), (1, 31, []), (1, 12, _MONTHS), (0, 7, _DAYS)]


def _number(text: str, low: int, high: int, names: list[str]) -> int:
    if text.lower() in names:
        return names.index(text.lower()) + low
    if not (text.isascii() and text.isdigit()) or not low <= int(text) <= high:
        raise ValueError(f"{text!r} doesn't fit")
    return int(text)


def _field(text: str, low: int, high: int, names: list[str]) -> set[int]:
    found: set[int] = set()
    for part in text.split(","):
        span, slash, step = part.partition("/")
        if slash and (not (step.isascii() and step.isdigit()) or int(step) == 0):
            raise ValueError(f"{part!r} has a wrong step")
        if span == "*":
            first, last = low, high
        elif "-" in span:
            first, last = (_number(end, low, high, names) for end in span.split("-", 1))
            if first > last:
                raise ValueError(f"{part!r} goes backwards")
        else:
            first = _number(span, low, high, names)
            last = high if slash else first
        found.update(range(first, last + 1, int(step) if slash else 1))
    return found


def _split(text: str) -> list[str]:
    fields = _SHORT.get(text.strip().lower(), text).split()
    if len(fields) != 5:
        raise ValueError("there must be five fields")
    return fields


def parse_cron(text: str) -> tuple[Numbers, Numbers, Numbers, Numbers, Numbers]:
    found = [_field(field, *about) for field, about in zip(_split(text), _FIELDS)]
    found[4] = {day % 7 for day in found[4]}
    minutes, hours, days, months, weekdays = (tuple(sorted(numbers)) for numbers in found)
    return minutes, hours, days, months, weekdays


def next_time(text: str, after: datetime) -> datetime | None:
    minutes, hours, days, months, weekdays = parse_cron(text)
    fields = _split(text)
    either = not fields[2].startswith("*") and not fields[4].startswith("*")
    day = after.replace(hour=0, minute=0, second=0, microsecond=0)
    for _ in range(8 * 366):
        of_month, of_week = day.day in days, day.isoweekday() % 7 in weekdays
        if day.month in months and (of_month or of_week if either else of_month and of_week):
            for hour in hours:
                for minute in minutes:
                    found = day.replace(hour=hour, minute=minute)
                    if found > after:
                        return found
        day += timedelta(1)
    return None
END_OF_FILE
cat > /app/workshop/projects.py <<'END_OF_FILE'
import heapq
from collections.abc import Mapping, Sequence

Tasks = Mapping[str, tuple[int, Sequence[str]]]


def _order(tasks: Tasks) -> list[str]:
    for name, (length, needs) in tasks.items():
        if length < 0 or any(need not in tasks for need in needs):
            raise ValueError(f"{name} can't be planned")
    done: set[str] = set()
    order: list[str] = []
    while len(order) < len(tasks):
        ready = [name for name, (_, needs) in tasks.items() if name not in done and done.issuperset(needs)]
        if not ready:
            raise ValueError("the tasks need each other in a circle")
        order += ready
        done.update(ready)
    return order


def _tails(tasks: Tasks) -> dict[str, int]:
    """The longest way from the start of each task to the end of the whole."""
    after = {name: 0 for name in tasks}
    for name in reversed(_order(tasks)):
        length, needs = tasks[name]
        after[name] += length
        for need in needs:
            after[need] = max(after[need], after[name])
    return after


def plan(tasks: Tasks) -> dict[str, tuple[int, int, int]]:
    tails = _tails(tasks)
    starts: dict[str, int] = {}
    for name in _order(tasks):
        starts[name] = max((starts[need] + tasks[need][0] for need in tasks[name][1]), default=0)
    whole = max((starts[name] + tasks[name][0] for name in tasks), default=0)
    return {
        name: (starts[name], starts[name] + tasks[name][0], whole - tails[name] - starts[name])
        for name in tasks
    }


def critical(tasks: Tasks) -> list[str]:
    found = plan(tasks)
    return sorted((name for name in found if found[name][2] == 0), key=lambda name: (found[name][0], name))


def with_people(tasks: Tasks, count: int) -> dict[str, tuple[int, int, int]]:
    if count < 1:
        raise ValueError("somebody has to do it")
    tails = _tails(tasks)
    found: dict[str, tuple[int, int, int]] = {}
    people = [(0, person) for person in range(count)]
    left = {name: len(set(needs)) for name, (_, needs) in tasks.items()}
    ready = {name: 0 for name in tasks if not left[name]}
    while len(found) < len(tasks):
        now, person = heapq.heappop(people)
        fits = [name for name, since in ready.items() if since <= now]
        if not fits:
            # Nothing to do until the next task can start.
            heapq.heappush(people, (min(ready.values()) if ready else people[0][0], person))
            continue
        name = min(fits, key=lambda name: (-tails[name], name))
        del ready[name]
        end = now + tasks[name][0]
        found[name] = (now, end, person)
        heapq.heappush(people, (end, person))
        for other, (_, needs) in tasks.items():
            if name in needs:
                left[other] -= 1
                if not left[other]:
                    ready[other] = max(found[need][1] for need in needs)
    return found
END_OF_FILE
cat > /app/workshop/sheets.py <<'END_OF_FILE'
from calendar import monthrange
from datetime import date, timedelta

_MONTHS = (
    "January February March April May June July August September October November December".split()
)
_DAYS = "Mo Tu We Th Fr Sa Su".split()


def month_sheet(year: int, month: int, first: int = 0) -> str:
    title = f"{_MONTHS[month - 1]} {year}"
    lines = [" " * ((21 - len(title)) // 2) + title, " ".join(_DAYS[first:] + _DAYS[:first])]
    start, count = monthrange(year, month)
    cells = ["  "] * ((start - first) % 7) + [f"{day:2}" for day in range(1, count + 1)]
    lines += [" ".join(cells[at:at + 7]).rstrip() for at in range(0, len(cells), 7)]
    return "\n".join(lines)


def week_number(day: date) -> tuple[int, int]:
    year, week, _ = day.isocalendar()
    return year, week


def week_days(year: int, week: int) -> list[date]:
    monday = date.fromisocalendar(year, week, 1)
    return [monday + timedelta(at) for at in range(7)]


def quarter(day: date, first_month: int = 1) -> tuple[int, int]:
    months = (day.month - first_month) % 12
    ends = day.year + (first_month > 1 and day.month >= first_month)
    return ends, months // 3 + 1
END_OF_FILE
cat > /app/workshop/spans.py <<'END_OF_FILE'
from calendar import monthrange
from datetime import date


def age(born: date, today: date) -> int:
    if born > today:
        raise ValueError("not born yet")
    return today.year - born.year - ((today.month, today.day) < (born.month, born.day))


def add_months(day: date, months: int) -> date:
    total = day.year * 12 + day.month - 1 + months
    year, month = total // 12, total % 12 + 1
    return date(year, month, min(day.day, monthrange(year, month)[1]))


def months_between(a: date, b: date) -> int:
    if b < a:
        return -months_between(b, a)
    months = (b.year - a.year) * 12 + b.month - a.month
    return months - (add_months(a, months) > b)


def describe(a: date, b: date) -> str:
    if b < a:
        raise ValueError("the end is before the start")
    months = months_between(a, b)
    counts = [(months // 12, "year"), (months % 12, "month"), ((b - add_months(a, months)).days, "day")]
    parts = [f"{count} {name}{'' if count == 1 else 's'}" for count, name in counts if count]
    return ", ".join(parts) or "0 days"
END_OF_FILE
cat > /app/workshop/feasts.py <<'END_OF_FILE'
from datetime import date, timedelta


def easter(year: int) -> date:
    if year < 1583:
        raise ValueError("the Gregorian calendar begins later")
    a, b, c = year % 19, year // 100, year % 100
    d = (19 * a + b - b // 4 - (b - (b + 8) // 25 + 1) // 3 + 15) % 30
    e = (32 + 2 * (b % 4) + 2 * (c // 4) - d - c % 4) % 7
    f = d + e - 7 * ((a + 11 * d + 22 * e) // 451) + 114
    return date(year, f // 31, f % 31 + 1)


def nth_weekday(year: int, month: int, weekday: int, nth: int) -> date:
    if nth == 0 or not 0 <= weekday <= 6:
        raise ValueError("no such day")
    if nth > 0:
        first = date(year, month, 1)
        day = first + timedelta((weekday - first.weekday()) % 7 + 7 * (nth - 1))
    else:
        after = date(year + month // 12, month % 12 + 1, 1) - timedelta(1)
        day = after - timedelta((after.weekday() - weekday) % 7 + 7 * (-nth - 1))
    if (day.year, day.month) != (year, month):
        raise ValueError("no such day")
    return day


def us_holidays(year: int) -> dict[date, str]:
    fixed = {"New Year's Day": (1, 1), "Independence Day": (7, 4), "Veterans Day": (11, 11), "Christmas Day": (12, 25)}
    if year >= 2021:
        fixed["Juneteenth"] = (6, 19)
    days = {
        nth_weekday(year, 1, 0, 3): "Martin Luther King Jr. Day",
        nth_weekday(year, 2, 0, 3): "Presidents' Day",
        nth_weekday(year, 5, 0, -1): "Memorial Day",
        nth_weekday(year, 9, 0, 1): "Labor Day",
        nth_weekday(year, 10, 0, 2): "Columbus Day",
        nth_weekday(year, 11, 3, 4): "Thanksgiving",
    }
    for name, (month, at) in fixed.items():
        days[date(year, month, at)] = name
    # The next year's first day can be observed in this one.
    for name, day in [(name, date(year, *day)) for name, day in fixed.items()] + [("New Year's Day", date(year + 1, 1, 1))]:
        shift = {5: -1, 6: 1}.get(day.weekday())
        if shift and (day + timedelta(shift)).year == year:
            days[day + timedelta(shift)] = f"{name} (observed)"
    return days
END_OF_FILE
cat > /app/workshop/workdays.py <<'END_OF_FILE'
from collections.abc import Iterable
from datetime import date, timedelta


def is_workday(day: date, holidays: Iterable[date] = ()) -> bool:
    return day.weekday() < 5 and day not in set(holidays)


def add_workdays(day: date, count: int, holidays: Iterable[date] = ()) -> date:
    holidays = set(holidays)
    step = timedelta(-1 if count < 0 else 1)
    if count == 0:
        while not is_workday(day, holidays):
            day += step
        return day
    left = abs(count)
    while left:
        day += step
        left -= is_workday(day, holidays)
    return day


def workdays_between(start: date, end: date, holidays: Iterable[date] = ()) -> int:
    if end < start:
        return -workdays_between(end, start, holidays)
    weeks, rest = divmod((end - start).days, 7)
    count = weeks * 5 + sum((start.weekday() + at) % 7 < 5 for at in range(rest))
    return count - sum(day.weekday() < 5 and start <= day < end for day in set(holidays))
END_OF_FILE
cat > /app/workshop/prefix.py <<'END_OF_FILE'
import heapq
from collections import Counter
from collections.abc import Mapping


def lengths(counts: Mapping[str, int]) -> dict[str, int]:
    heap = [(count, at, [symbol]) for at, (symbol, count) in enumerate(counts.items()) if count > 0]
    if len(heap) == 1:
        return {heap[0][2][0]: 1}
    found = {symbol: 0 for _, _, some in heap for symbol in some}
    heapq.heapify(heap)
    at = len(counts)
    while len(heap) > 1:
        one, two = heapq.heappop(heap), heapq.heappop(heap)
        together = one[2] + two[2]
        for symbol in together:
            found[symbol] += 1
        heapq.heappush(heap, (one[0] + two[0], at, together))
        at += 1
    return found


def codes(lengths: Mapping[str, int]) -> dict[str, str]:
    if any(length < 1 for length in lengths.values()):
        raise ValueError("a code can't be empty")
    made: dict[str, str] = {}
    code, before = 0, 0
    for symbol, length in sorted(lengths.items(), key=lambda item: (item[1], item[0])):
        code <<= length - before
        before = length
        if code >> length:
            raise ValueError("the lengths don't fit into one tree")
        made[symbol] = f"{code:0{length}b}"
        code += 1
    return made


def encode(text: str) -> tuple[dict[str, int], str]:
    found = lengths(Counter(text))
    made = codes(found)
    return found, "".join(made[letter] for letter in text)


def decode(lengths: Mapping[str, int], bits: str) -> str:
    known = {code: symbol for symbol, code in codes(lengths).items()}
    longest, code = max(lengths.values(), default=0), ""
    out: list[str] = []
    for bit in bits:
        code += bit
        if code in known:
            out.append(known[code])
            code = ""
        elif len(code) >= longest:
            raise ValueError("the bits lead nowhere")
    if code:
        raise ValueError("it ends in the middle")
    return "".join(out)
END_OF_FILE
cat > /app/workshop/ciphers.py <<'END_OF_FILE'
from itertools import cycle

_MORSE = dict(zip(
    "ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789",
    (".- -... -.-. -.. . ..-. --. .... .. .--- -.- .-.. -- -. --- .--. --.- .-. ... - ..- ...- .-- -..- "
     "-.-- --.. ----- .---- ..--- ...-- ....- ..... -.... --... ---.. ----.").split(),
))


def _move(letter: str, by: int) -> str:
    for first in "aA":
        if first <= letter <= chr(ord(first) + 25):
            return chr((ord(letter) - ord(first) + by) % 26 + ord(first))
    return letter


def shift(text: str, by: int) -> str:
    return "".join(_move(letter, by) for letter in text)


def vigenere(text: str, key: str, back: bool = False) -> str:
    if not (key.isascii() and key.isalpha()):
        raise ValueError("the key must be letters")
    steps = cycle([(ord(letter) - 97) * (-1 if back else 1) for letter in key.lower()])
    return "".join(
        _move(letter, next(steps)) if letter.isascii() and letter.isalpha() else letter for letter in text
    )


def _places(size: int, count: int) -> list[int]:
    if count < 1:
        raise ValueError("count must be at least 1")
    turn = max(1, 2 * count - 2)
    return sorted(range(size), key=lambda at: (min(at % turn, turn - at % turn), at))


def rail(text: str, count: int) -> str:
    return "".join(text[at] for at in _places(len(text), count))


def unrail(text: str, count: int) -> str:
    out = [""] * len(text)
    for sign, at in zip(text, _places(len(text), count)):
        out[at] = sign
    return "".join(out)


def morse(text: str) -> str:
    try:
        return " / ".join(" ".join(_MORSE[sign] for sign in word) for word in text.upper().split())
    except KeyError as error:
        raise ValueError(f"no code for {error.args[0]!r}") from None


def unmorse(text: str) -> str:
    known = {code: sign for sign, code in _MORSE.items()}
    if not text:
        return ""
    try:
        return " ".join("".join(known[code] for code in word.split(" ")) for word in text.split(" / "))
    except KeyError as error:
        raise ValueError(f"no sign for {error.args[0]!r}") from None
END_OF_FILE
cat > /app/workshop/numbers.py <<'END_OF_FILE'
from collections.abc import Iterable


def write_uint(number: int) -> bytes:
    if number < 0:
        raise ValueError("the number is negative")
    out = bytearray()
    while number > 127:
        out.append(number & 127 | 128)
        number >>= 7
    out.append(number)
    return bytes(out)


def read_uint(data: bytes, at: int = 0) -> tuple[int, int]:
    number, shift = 0, 0
    while True:
        if at >= len(data):
            raise ValueError("it ends in the middle")
        byte = data[at]
        at += 1
        number |= (byte & 127) << shift
        shift += 7
        if byte < 128:
            if byte == 0 and shift > 7:
                raise ValueError("a needless byte")
            return number, at


def write_int(number: int) -> bytes:
    return write_uint(number * 2 if number >= 0 else -number * 2 - 1)


def read_int(data: bytes, at: int = 0) -> tuple[int, int]:
    number, at = read_uint(data, at)
    return (-(number + 1) // 2 if number % 2 else number // 2), at


def pack_list(numbers: Iterable[int]) -> bytes:
    every = list(numbers)
    out = write_uint(len(every))
    if every:
        out += write_int(every[0])
    for before, after in zip(every, every[1:]):
        out += write_uint(after - before)
    return out


def unpack_list(data: bytes) -> list[int]:
    count, at = read_uint(data)
    numbers: list[int] = []
    for index in range(count):
        step, at = read_uint(data, at) if index else read_int(data, at)
        numbers.append(step + (numbers[-1] if numbers else 0))
    if at != len(data):
        raise ValueError("something is left over")
    return numbers
END_OF_FILE
cat > /app/workshop/dumps.py <<'END_OF_FILE'
import re


def _hex(row: bytes, width: int) -> str:
    cells = [f"{byte:02x}" for byte in row] + ["  "] * (width - len(row))
    half = width // 2
    return " ".join(cells) if width < 4 else " ".join(cells[:half]) + "  " + " ".join(cells[half:])


def dump(data: bytes, width: int = 16) -> str:
    lines: list[str] = []
    before: bytes | None = None
    for at in range(0, len(data), width):
        row = data[at:at + width]
        if row == before:
            if lines[-1] != "*":
                lines.append("*")
            continue
        before = row
        signs = "".join(chr(byte) if 32 <= byte < 127 else "." for byte in row)
        lines.append(f"{at:08x}  {_hex(row, width)}  |{signs}|")
    return "\n".join([*lines, f"{len(data):08x}"]) if data else ""


def undump(text: str) -> bytes:
    out, row, star = bytearray(), b"", False
    for line in text.splitlines():
        if line == "*":
            if not row:
                raise ValueError("nothing to repeat")
            star = True
            continue
        found = re.fullmatch(r"([0-9a-f]{8,})(?:  ((?:[0-9a-f]{2} {1,2})+) *\|.*\|)?", line)
        if not found:
            raise ValueError(f"not a line of a dump: {line!r}")
        at = int(found[1], 16)
        while star and len(out) < at:
            out += row
        star = False
        if len(out) != at:
            raise ValueError("the places don't fit")
        row = bytes.fromhex(found[2] or "")
        out += row
    if star or row:
        raise ValueError("the last line is missing")
    return bytes(out)
END_OF_FILE
cat > /app/workshop/runs.py <<'END_OF_FILE'
import re
from collections.abc import Iterator


def _runs[Items: (str, bytes)](items: Items) -> Iterator[tuple[Items, int]]:
    at = 0
    while at < len(items):
        end = at
        while end < len(items) and items[end] == items[at]:
            end += 1
        yield items[at:at + 1], end - at
        at = end


def pack(data: bytes) -> bytes:
    out, plain = bytearray(), bytearray()

    def flush() -> None:
        for at in range(0, len(plain), 128):
            some = plain[at:at + 128]
            out.append(len(some) - 1)
            out.extend(some)
        plain.clear()

    for value, count in _runs(bytes(data)):
        while count:
            some = min(count, 128)
            count -= some
            if some > 2 or some == 2 and not plain:
                flush()
                out.append(257 - some)
                out.extend(value)
            else:
                plain.extend(value * some)
    flush()
    return bytes(out)


def unpack(packed: bytes) -> bytes:
    out, at = bytearray(), 0
    while at < len(packed):
        n = packed[at]
        at += 1
        if n == 128:
            continue
        size = n + 1 if n < 128 else 1
        some = packed[at:at + size]
        if len(some) < size:
            raise ValueError("it ends too early")
        out.extend(some if n < 128 else some * (257 - n))
        at += size
    return bytes(out)


def encode_runs(text: str) -> str:
    out = ""
    for sign, count in _runs(text):
        out += (str(count) if count > 1 else "") + ("\\" if sign in "0123456789\\" else "") + sign
    return out


def decode_runs(text: str) -> str:
    out, at = "", 0
    step = re.compile(r"([1-9][0-9]*)?(?:\\([0-9\\])|([^0-9\\]))", re.DOTALL)
    while at < len(text):
        found = step.match(text, at)
        if not found or found[1] == "1":
            raise ValueError(f"can't be read at {at}")
        out += (found[2] or found[3]) * int(found[1] or 1)
        at = found.end()
    return out
END_OF_FILE
cat > /app/workshop/bases.py <<'END_OF_FILE'
_FIFTY = "123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz"
_THIRTY = "0123456789ABCDEFGHJKMNPQRSTVWXYZ"


def encode58(data: bytes) -> str:
    number, out = int.from_bytes(data, "big"), ""
    while number:
        number, digit = divmod(number, 58)
        out = _FIFTY[digit] + out
    return "1" * (len(data) - len(data.lstrip(b"\0"))) + out


def decode58(text: str) -> bytes:
    number = 0
    for sign in text:
        digit = _FIFTY.find(sign)
        if digit < 0:
            raise ValueError(f"{sign!r} is not in the alphabet")
        number = number * 58 + digit
    zeros = len(text) - len(text.lstrip("1"))
    return b"\0" * zeros + number.to_bytes((number.bit_length() + 7) // 8, "big")


def encode32(data: bytes) -> str:
    out, held, bits = "", 0, 0
    for byte in data:
        held, bits = held << 8 | byte, bits + 8
        while bits >= 5:
            bits -= 5
            out += _THIRTY[held >> bits]
            held &= (1 << bits) - 1
    return out + (_THIRTY[held << 5 - bits] if bits else "")


def decode32(text: str) -> bytes:
    signs = text.upper().replace("-", "").translate(str.maketrans("OIL", "011"))
    out, held, bits = bytearray(), 0, 0
    for sign in signs:
        digit = _THIRTY.find(sign)
        if digit < 0:
            raise ValueError(f"{sign!r} is not in the alphabet")
        held, bits = held << 5 | digit, bits + 5
        if bits >= 8:
            bits -= 8
            out.append(held >> bits)
            held &= (1 << bits) - 1
    if held or bits >= 5:
        raise ValueError("it ends in the middle")
    return bytes(out)
END_OF_FILE
cat > /app/workshop/bowling.py <<'END_OF_FILE'
class Bowling:
    def __init__(self) -> None:
        self._rolls: list[int] = []

    def _starts(self, rolls: list[int]) -> tuple[list[int], int | None]:
        """Where each frame begins, and the pins that stand for the next ball (None: it is over)."""
        starts: list[int] = []
        at = 0
        for frame in range(1, 11):
            starts.append(at)
            if at >= len(rolls):
                return starts, 10
            first = rolls[at]
            if frame < 10:
                if first == 10:
                    at += 1
                    continue
                if at + 1 >= len(rolls):
                    return starts, 10 - first
                at += 2
                continue
            last = rolls[at:]
            if len(last) == 1:
                return starts, 10 if first == 10 else 10 - first
            if len(last) == 2 and sum(last) >= 10:
                return starts, 10 if sum(last) in (10, 20) and (first < 10 or last[1] == 10) else 10 - last[1]
        return starts, None

    @property
    def is_over(self) -> bool:
        return self._starts(self._rolls)[1] is None

    @property
    def frame(self) -> int | None:
        starts, standing = self._starts(self._rolls)
        return None if standing is None else len(starts)

    def roll(self, pins: int) -> None:
        standing = self._starts(self._rolls)[1]
        if standing is None or type(pins) is not int or not 0 <= pins <= standing:
            raise ValueError(f"{pins} pins can't fall now")
        self._rolls.append(pins)

    def frames(self) -> list[int]:
        return self._sums(self._rolls)

    def _sums(self, rolls: list[int]) -> list[int]:
        sums: list[int] = []
        total = 0
        for at in self._starts(rolls)[0]:
            size = 3 if sum(rolls[at:at + 2]) >= 10 else 2
            balls = rolls[at:at + size]
            if len(balls) < size:
                break
            total += sum(balls)
            sums.append(total)
        return sums

    def score(self) -> int:
        return (self.frames() or [0])[-1]

    def best_possible(self) -> int:
        rolls = list(self._rolls)
        while (standing := self._starts(rolls)[1]) is not None:
            rolls.append(standing)
        return self._sums(rolls)[-1]
END_OF_FILE
cat > /app/workshop/fleet.py <<'END_OF_FILE'
import re
from collections.abc import Mapping


class Fleet:
    def __init__(self, size: int, ships: Mapping[str, tuple[str, int, str]]) -> None:
        if not 1 <= size <= 26:
            raise ValueError("no such board")
        self._size = size
        self._ships: dict[str, set[tuple[int, int]]] = {}
        self._shots: set[tuple[int, int]] = set()
        taken: set[tuple[int, int]] = set()
        for name, (first, length, way) in ships.items():
            x, y = self._place(first)
            if length < 1 or way not in ("right", "down"):
                raise ValueError(f"{name} can't be placed")
            cells = {(x + at, y) if way == "right" else (x, y + at) for at in range(length)}
            around = {(a + dx, b + dy) for a, b in cells for dx in (-1, 0, 1) for dy in (-1, 0, 1)}
            if around & taken or max(max(cell) for cell in cells) >= size:
                raise ValueError(f"{name} can't be placed")
            taken |= cells
            self._ships[name] = cells

    def _place(self, square: str) -> tuple[int, int]:
        found = re.fullmatch(r"([A-Z])([1-9][0-9]?)", square)
        if not found:
            raise ValueError(f"there is no square {square!r}")
        x, y = ord(found[1]) - 65, int(found[2]) - 1
        if x >= self._size or y >= self._size:
            raise ValueError(f"{square} is outside")
        return x, y

    def _is_over(self) -> bool:
        return all(cells <= self._shots for cells in self._ships.values())

    def shoot(self, square: str) -> str:
        cell = self._place(square)
        if cell in self._shots or self._is_over():
            raise ValueError(f"no shot at {square} now")
        self._shots.add(cell)
        for name, cells in self._ships.items():
            if cell in cells:
                if not cells <= self._shots:
                    return "hit"
                return "won" if self._is_over() else f"sunk {name}"
        return "miss"

    def sea(self, hidden: bool = True) -> list[str]:
        signs = {cell: "o" for cell in self._shots}
        for cells in self._ships.values():
            is_sunk = cells <= self._shots
            for cell in cells:
                if cell in self._shots:
                    signs[cell] = "#" if is_sunk else "x"
                elif not hidden:
                    signs[cell] = "S"
        return ["".join(signs.get((x, y), ".") for x in range(self._size)) for y in range(self._size)]
END_OF_FILE
cat > /app/workshop/codes.py <<'END_OF_FILE'
from collections import Counter
from collections.abc import Sequence
from itertools import product

Guess = tuple[str, tuple[int, int]]


def judge(secret: str, guess: str) -> tuple[int, int]:
    if len(secret) != len(guess):
        raise ValueError("the lengths differ")
    right = sum(a == b for a, b in zip(secret, guess))
    return right, sum((Counter(secret) & Counter(guess)).values()) - right


def possible(colors: str, length: int, guesses: Sequence[Guess]) -> list[str]:
    codes = ("".join(code) for code in product(sorted(colors), repeat=length))
    return [code for code in codes if all(judge(code, guess) == answer for guess, answer in guesses)]


def next_guess(colors: str, length: int, guesses: Sequence[Guess]) -> str:
    codes = possible(colors, length, guesses)
    if not codes:
        raise ValueError("no code fits")
    return min(codes, key=lambda guess: max(Counter(judge(code, guess) for code in codes).values()))


def play(colors: str, secret: str) -> list[str]:
    if not set(secret) <= set(colors) or not secret:
        raise ValueError("the secret has other colors")
    size = len(secret)
    first, second = (sorted(colors) * 2)[:2] if len(colors) > 1 else (colors, colors)
    guess = first * (size // 2) + second * (size - size // 2)
    guesses: list[Guess] = []
    while True:
        guesses.append((guess, judge(secret, guess)))
        if guess == secret:
            return [guess for guess, _ in guesses]
        guess = next_guess(colors, size, guesses)
END_OF_FILE
cat > /app/workshop/poker.py <<'END_OF_FILE'
from collections import Counter
from collections.abc import Iterable, Mapping, Sequence
from itertools import combinations

_RANKS = "23456789TJQKA"
_NAMES = [
    "high card", "pair", "two pairs", "three of a kind", "straight", "flush", "full house",
    "four of a kind", "straight flush",
]


def _check(cards: Iterable[str], least: int = 5, most: int = 7) -> list[str]:
    every = list(cards)
    if not least <= len(every) <= most or len(set(every)) != len(every):
        raise ValueError("wrong number of cards, or one of them twice")
    for card in every:
        if len(card) != 2 or card[0] not in _RANKS or card[1] not in "CDHS":
            raise ValueError(f"there is no card {card!r}")
    return every


def _value(hand: Sequence[str]) -> tuple[int, list[int]]:
    counts = Counter(_RANKS.index(card[0]) for card in hand)
    ranks = sorted(counts, key=lambda rank: (-counts[rank], -rank))
    shape = tuple(counts[rank] for rank in ranks)
    is_flush = len({card[1] for card in hand}) == 1
    is_straight = len(ranks) == 5 and ranks[0] - ranks[4] == 4
    if ranks == [12, 3, 2, 1, 0]:
        is_straight, ranks = True, [3, 2, 1, 0, -1]
    if is_straight or is_flush:
        kind = 8 if is_straight and is_flush else 5 if is_flush else 4
    else:
        kind = {(4, 1): 7, (3, 2): 6, (3, 1, 1): 3, (2, 2, 1): 2, (2, 1, 1, 1): 1}.get(shape, 0)
    return kind, ranks


def name(hand: Iterable[str]) -> str:
    return _NAMES[_value(_check(hand, most=5))[0]]


def best(cards: Iterable[str]) -> list[str]:
    highest = max(combinations(_check(cards), 5), key=_value)
    return list(highest)


def winners(hands: Mapping[str, Sequence[str]]) -> list[str]:
    every = [card for cards in hands.values() for card in cards]
    if not hands or len(set(every)) != len(every):
        raise ValueError("no hands, or a card is there twice")
    values = {person: _value(best(cards)) for person, cards in hands.items()}
    highest = max(values.values())
    return sorted(person for person, value in values.items() if value == highest)
END_OF_FILE
cat > /app/workshop/words.py <<'END_OF_FILE'
from collections.abc import Iterable, Mapping

_VALUES = {
    letter: value
    for value, letters in {1: "AEILNORSTU", 2: "DG", 3: "BCMP", 4: "FHVWY", 5: "K", 8: "JX", 10: "QZ"}.items()
    for letter in letters
}


class Board:
    def __init__(self, words: Iterable[str]) -> None:
        self._words = {word.upper() for word in words}
        self._cells: dict[tuple[int, int], str] = {}

    def play(self, word: str, x: int, y: int, way: str) -> int:
        word = word.upper()
        if way not in ("right", "down") or word not in self._words or len(word) < 2:
            raise ValueError(f"{word} can't be laid")
        dx, dy = (1, 0) if way == "right" else (0, 1)
        laid = {(x + at * dx, y + at * dy): letter for at, letter in enumerate(word)}
        new = {place for place in laid if place not in self._cells}
        if any(self._cells[place] != laid[place] for place in laid if place not in new):
            raise ValueError("another letter lies there")
        if not new or self._cells and len(new) == len(laid):
            raise ValueError("it must use a letter that lies there, and lay one")
        cells = self._cells | laid
        made = [self._row(cells, x, y, dx, dy)]
        made += [self._row(cells, *place, dy, dx) for place in sorted(new)]
        if made[0] != word or any(len(row) > 1 and row not in self._words for row in made):
            raise ValueError("a row is no word")
        self._cells = cells
        points = sum(_VALUES[letter] for row in made if len(row) > 1 for letter in row)
        return points + (50 if len(new) >= 7 else 0)

    @staticmethod
    def _row(cells: Mapping[tuple[int, int], str], x: int, y: int, dx: int, dy: int) -> str:
        while (x - dx, y - dy) in cells:
            x, y = x - dx, y - dy
        row = ""
        while (x, y) in cells:
            row, x, y = row + cells[x, y], x + dx, y + dy
        return row

    def rows(self) -> list[str]:
        if not self._cells:
            return []
        xs, ys = [x for x, _ in self._cells], [y for _, y in self._cells]
        return [
            "".join(self._cells.get((x, y), ".") for x in range(min(xs), max(xs) + 1))
            for y in range(min(ys), max(ys) + 1)
        ]
END_OF_FILE
cat > /app/workshop/rows.py <<'END_OF_FILE'
class Rows:
    def __init__(self, width: int, height: int, wanted: int, drops: bool = False) -> None:
        if min(width, height, wanted) < 1:
            raise ValueError("no such game")
        self._width, self._height, self._wanted, self._drops = width, height, wanted, drops
        self._cells: dict[tuple[int, int], str] = {}
        self._moves: list[tuple[int, int]] = []
        self._is_over = False

    @property
    def turn(self) -> str | None:
        return None if self._is_over else "XO"[len(self._moves) % 2]

    def _target(self, column: int, row: int | None) -> tuple[int, int]:
        if self._drops:
            if row is not None or not 0 <= column < self._width:
                raise ValueError("no such place")
            row = next((y for y in range(self._height - 1, -1, -1) if (column, y) not in self._cells), -1)
        if row is None or not (0 <= column < self._width and 0 <= row < self._height):
            raise ValueError("no such place")
        if (column, row) in self._cells:
            raise ValueError("the place is taken")
        return column, row

    def _wins(self, place: tuple[int, int], sign: str | None) -> bool:
        def count(dx: int, dy: int) -> int:
            (x, y), found = place, 0
            while self._cells.get((x + dx, y + dy)) == sign:
                x, y, found = x + dx, y + dy, found + 1
            return found

        return any(
            count(dx, dy) + count(-dx, -dy) + 1 >= self._wanted for dx, dy in ((1, 0), (0, 1), (1, 1), (1, -1))
        )

    def play(self, column: int, row: int | None = None) -> str | None:
        if self._is_over:
            raise ValueError("the game is over")
        place, sign = self._target(column, row), "XO"[len(self._moves) % 2]
        self._cells[place] = sign
        self._moves.append(place)
        won = self._wins(place, sign)
        self._is_over = won or len(self._moves) == self._width * self._height
        return "won" if won else "draw" if self._is_over else None

    def undo(self) -> None:
        if not self._moves:
            raise ValueError("there is nothing to take back")
        del self._cells[self._moves.pop()]
        self._is_over = False

    def board(self) -> list[str]:
        return ["".join(self._cells.get((x, y), ".") for x in range(self._width)) for y in range(self._height)]

    def winning_moves(self) -> list[tuple[int, int]]:
        if self._is_over:
            return []
        found = []
        rows: list[int | None] = [None] if self._drops else [*range(self._height)]
        for x in range(self._width):
            for y in rows:
                try:
                    place = self._target(x, y)
                except ValueError:
                    continue
                if self._wins(place, self.turn):
                    found.append(place)
        return sorted(found)
END_OF_FILE
cat > /app/workshop/elevator.py <<'END_OF_FILE'
class Elevator:
    def __init__(self, floors: int, start: int = 0) -> None:
        if floors < 1 or not 0 <= start < floors:
            raise ValueError("no such house")
        self._floors, self.floor = floors, start
        self.way: str | None = None
        self._inside: set[int] = set()
        self._calls: set[tuple[int, str]] = set()

    def _check(self, floor: int) -> None:
        if type(floor) is not int or not 0 <= floor < self._floors:
            raise ValueError(f"there is no floor {floor}")

    def call(self, floor: int, way: str) -> None:
        self._check(floor)
        last = self._floors - 1 if way == "up" else 0
        if way not in ("up", "down") or floor == last:
            raise ValueError(f"nobody can go {way} from {floor}")
        self._calls.add((floor, way))

    def go(self, floor: int) -> None:
        self._check(floor)
        self._inside.add(floor)

    def _wanted(self) -> set[int]:
        return self._inside | {floor for floor, _ in self._calls}

    def _further(self, way: str) -> bool:
        return any(floor > self.floor if way == "up" else floor < self.floor for floor in self._wanted())

    def step(self) -> str:
        wanted = self._wanted()
        if not wanted:
            self.way = None
            return "wait"
        if self.way is None and self.floor not in wanted:
            nearest = min(wanted, key=lambda floor: (abs(floor - self.floor), floor))
            self.way = "up" if nearest > self.floor else "down"
        goes_on = self.way is not None and self._further(self.way)
        here = {way for floor, way in self._calls if floor == self.floor}
        if self.floor in self._inside or here and (not goes_on or self.way in here):
            return self._open(goes_on)
        if not goes_on or self.way is None:
            self.way = "down" if self.way == "up" else "up"
        self.floor += 1 if self.way == "up" else -1
        return self.way

    def _open(self, goes_on: bool) -> str:
        self._inside.discard(self.floor)
        served = {self.way} if goes_on else {"up", "down"}
        self._calls -= {(self.floor, way) for way in served}
        if not self._wanted():
            self.way = None
        return f"open {self.floor}"
END_OF_FILE
cat > /app/workshop/vending.py <<'END_OF_FILE'
from collections.abc import Mapping


class Refused(ValueError):
    def __init__(self, reason: str) -> None:
        super().__init__(reason)
        self.reason = reason


class Vending:
    def __init__(self, slots: Mapping[str, tuple[str, int, int]], coins: Mapping[int, int]) -> None:
        self._slots = dict(slots)
        self._coins = dict(coins)
        self._put: list[int] = []

    @property
    def credit(self) -> int:
        return sum(self._put)

    def insert(self, coin: int) -> None:
        if type(coin) is not int or coin not in (5, 10, 20, 50, 100, 200):
            raise ValueError(f"{coin} is no coin")
        self._put.append(coin)

    def buy(self, slot: str) -> tuple[str, list[int]]:
        if slot not in self._slots:
            raise Refused("unknown")
        name, price, count = self._slots[slot]
        if count < 1:
            raise Refused("sold out")
        if self.credit < price:
            raise Refused("credit")
        coins = dict(self._coins)
        for coin in self._put:
            coins[coin] = coins.get(coin, 0) + 1
        change = _change(self.credit - price, coins)
        if change is None:
            raise Refused("change")
        for coin in change:
            coins[coin] -= 1
        self._coins, self._put = coins, []
        self._slots[slot] = name, price, count - 1
        return name, change

    def cancel(self) -> list[int]:
        back, self._put = self._put, []
        return back

    def refill(self, slot: str, count: int) -> None:
        if slot not in self._slots or count < 0:
            raise ValueError("it can't be refilled")
        name, price, left = self._slots[slot]
        self._slots[slot] = name, price, left + count

    def takings(self) -> int:
        return sum(coin * count for coin, count in self._coins.items())


def _change(cents: int, coins: Mapping[int, int]) -> list[int] | None:
    """The fewest coins for every sum, one kind of coin after the other."""
    best: dict[int, list[int]] = {0: []}
    for coin in sorted(coins, reverse=True):
        now: dict[int, list[int]] = {}
        for total, some in best.items():
            for more in range(min(coins[coin], (cents - total) // coin) + 1):
                reached = total + more * coin
                if reached not in now or len(some) + more < len(now[reached]):
                    now[reached] = some + [coin] * more
        best = now
    return best.get(cents)
END_OF_FILE
cat > /app/workshop/heating.py <<'END_OF_FILE'
from collections.abc import Mapping, Sequence


class Heating:
    def __init__(self, plan: Mapping[int, Sequence[tuple[int, float]]], low: float = 7.0, swing: float = 0.5) -> None:
        self._steps = sorted((day * 1440 + minute, degrees) for day, some in plan.items() for minute, degrees in some)
        if any(not 0 <= minute < 1440 for some in plan.values() for minute, _ in some) or set(plan) - set(range(7)):
            raise ValueError("no such time")
        self._low, self._swing = low, swing
        self._boost: tuple[float, float] | None = None
        self._away: float | None = None
        self._is_on = False
        self._last: tuple[float, float] | None = None

    def wanted(self, weekday: int, minute: int) -> float:
        if not self._steps:
            return self._low
        now = weekday * 1440 + minute
        before = [degrees for at, degrees in self._steps if at <= now]
        return before[-1] if before else self._steps[-1][1]

    def boost(self, degrees: float, now: float, seconds: float) -> None:
        if seconds <= 0:
            raise ValueError("a boost takes some time")
        self._boost = (degrees, now + seconds)

    def away(self, until: float | None) -> None:
        self._away = until

    def _target(self, now: float, weekday: int, minute: int) -> float:
        if self._away is not None and now < self._away:
            return self._low
        if self._boost and now < self._boost[1]:
            return self._boost[0]
        return self.wanted(weekday, minute)

    def update(self, now: float, weekday: int, minute: int, measured: float | None) -> bool:
        target = self._target(now, weekday, minute)
        if measured is None:
            if self._last is None or now - self._last[0] >= 600:
                self._is_on = self._last is not None and self._last[1] < self._low < target
            return self._is_on
        self._last = (now, measured)
        if measured < self._low or measured < target - self._swing:
            self._is_on = True
        elif measured >= target + self._swing:
            self._is_on = False
        return self._is_on
END_OF_FILE
cat > /app/workshop/alarmsystem.py <<'END_OF_FILE'
from collections.abc import Mapping


class AlarmSystem:
    def __init__(self, code: str, sensors: Mapping[str, str], exit_time: float = 30, entry_time: float = 20) -> None:
        if set(sensors.values()) - {"door", "motion", "smoke"}:
            raise ValueError("there is no such kind of sensor")
        self._code, self._sensors = code, dict(sensors)
        self._times = {"leaving": exit_time, "entering": entry_time}
        self._open: set[str] = set()
        self._wrong, self._stay = 0, False
        self.state = "off"
        self._since: float = 0
        self.log: list[tuple[float, str]] = []

    def _set(self, now: float, state: str) -> None:
        if state != self.state:
            self.state, self._since = state, now
            self.log.append((now, state))

    def at(self, now: float) -> str:
        if self.state in self._times and now >= self._since + self._times[self.state]:
            is_fine = self.state == "leaving" and not self._open
            self._set(self._since + self._times[self.state], "armed" if is_fine else "alarm")
        return self.state

    def _is_right(self, now: float, code: str) -> bool:
        self._wrong = 0 if code == self._code else self._wrong + 1
        if self._wrong >= 3:
            self._wrong = 0
            self._set(now, "alarm")
        return code == self._code

    def arm(self, now: float, code: str, stay: bool = False) -> bool:
        self.at(now)
        if not self._is_right(now, code) or self.state != "off" or self._open:
            return False
        self._stay = stay
        self._set(now, "leaving")
        return True

    def disarm(self, now: float, code: str) -> bool:
        self.at(now)
        if not self._is_right(now, code):
            return False
        self._set(now, "off")
        return True

    def _kind(self, sensor: str) -> str:
        if sensor not in self._sensors:
            raise ValueError(f"there is no sensor {sensor}")
        return self._sensors[sensor]

    def trigger(self, now: float, sensor: str) -> None:
        kind = self._kind(sensor)
        self.at(now)
        if kind == "door":
            self._open.add(sensor)
        if kind == "smoke":
            self._set(now, "alarm")
        elif self.state == "armed" and kind == "door":
            self._set(now, "entering")
        elif self.state == "armed" and not self._stay:
            self._set(now, "alarm")

    def close(self, now: float, door: str) -> None:
        if self._kind(door) != "door":
            raise ValueError(f"{door} is no door")
        self.at(now)
        self._open.discard(door)
END_OF_FILE
cat > /app/workshop/splitting.py <<'END_OF_FILE'
from collections.abc import Iterable


def split(cents: int, count: int) -> list[int]:
    if count < 1:
        raise ValueError("count must be at least 1")
    return by_weight(cents, [1] * count)


def by_weight(cents: int, weights: Iterable[int]) -> list[int]:
    every = list(weights)
    total = sum(every)
    if total <= 0 or min(every) < 0:
        raise ValueError("weights must not be negative, nor all zero")
    sign, size = (-1 if cents < 0 else 1), abs(cents)
    parts = [size * weight // total for weight in every]
    rests = [size * weight % total for weight in every]
    order = sorted(range(len(every)), key=lambda at: -rests[at])
    for at in order[: size - sum(parts)]:
        parts[at] += 1
    return [sign * part for part in parts]
END_OF_FILE
cat > /app/workshop/writing.py <<'END_OF_FILE'
import re

_SIGNS = {"USD": "$", "EUR": "€", "GBP": "£", "JPY": "¥", "CHF": "CHF"}
_LOCALES = {"en": (",", "."), "de": (".", ","), "fr": ("\u202f", ",")}


def format_money(cents: int, currency: str = "USD", locale: str = "en") -> str:
    if currency not in _SIGNS or locale not in _LOCALES:
        raise ValueError("unknown currency or locale")
    group, point = _LOCALES[locale]
    sign, size = _SIGNS[currency], abs(cents)
    whole, rest = (size, 0) if currency == "JPY" else divmod(size, 100)
    text = f"{whole:,}".replace(",", group)
    if currency != "JPY":
        text += f"{point}{rest:02}"
    if locale == "en":
        text = sign + (" " if len(sign) > 1 else "") + text
    else:
        text += "\u00a0" + sign
    return ("-" if cents < 0 else "") + text


def parse_money(text: str) -> int:
    bare = text.strip()
    negative = False
    if bare.startswith("(") and bare.endswith(")"):
        bare, negative = bare[1:-1].strip(), True
    signs = r"(?:\$|€|£|¥|CHF)"
    found = re.fullmatch(rf"(-?)\s*{signs}?\s*(-?)\s*([0-9.,]+)\s*{signs}?", bare)
    if not found or found[1] and found[2] or negative and (found[1] or found[2]):
        raise ValueError(f"not an amount: {text!r}")
    number = re.fullmatch(r"(.*?)(?:[.,]([0-9]{1,2}))?", found[3])
    assert number
    whole, fraction = number[1], number[2] or ""
    if not re.fullmatch(r"[0-9]+|[0-9]{1,3}(?:,[0-9]{3})+|[0-9]{1,3}(?:\.[0-9]{3})+", whole):
        raise ValueError(f"not an amount: {text!r}")
    if fraction and len(whole) < len(found[3]) and found[3][len(whole)] in whole:
        raise ValueError(f"not an amount: {text!r}")
    cents = int(re.sub(r"[.,]", "", whole)) * 100 + int(fraction.ljust(2, "0") or 0)
    return -cents if negative or found[1] or found[2] else cents
END_OF_FILE
cat > /app/workshop/loans.py <<'END_OF_FILE'
from decimal import ROUND_CEILING, ROUND_HALF_UP, Decimal, localcontext

Rate = int | str | Decimal


def _rate(cents: int, yearly_percent: Rate, months: int) -> Decimal:
    if isinstance(yearly_percent, float):
        raise TypeError("a float can't hold a rate exactly")
    rate = Decimal(yearly_percent)
    if cents < 1 or months < 1 or rate < 0:
        raise ValueError("nothing to pay back")
    return rate / 1200


def payment(cents: int, yearly_percent: Rate, months: int) -> int:
    with localcontext() as context:
        context.prec = 50
        rate = _rate(cents, yearly_percent, months)
        if rate == 0:
            return -(-cents // months)
        exact = cents * rate / (1 - (1 + rate) ** -months)
        return int(exact.quantize(Decimal(1), ROUND_CEILING))


def schedule(cents: int, yearly_percent: Rate, months: int) -> list[dict[str, int]]:
    each = payment(cents, yearly_percent, months)
    rows: list[dict[str, int]] = []
    left = cents
    with localcontext() as context:
        context.prec = 50
        rate = _rate(cents, yearly_percent, months)
        for month in range(1, months + 1):
            interest = int((left * rate).quantize(Decimal(1), ROUND_HALF_UP))
            paid = left + interest if month == months else min(each, left + interest)
            left -= paid - interest
            rows.append({
                "month": month, "interest": interest, "principal": paid - interest, "payment": paid, "left": left,
            })
            if left == 0:
                break
    return rows
END_OF_FILE
cat > /app/workshop/taxes.py <<'END_OF_FILE'
from collections.abc import Iterable
from fractions import Fraction
from math import floor

Percent = int | str


def _round(exact: Fraction) -> int:
    size = floor(abs(exact) + Fraction(1, 2))
    return -size if exact < 0 else size


def income_tax(cents: int, brackets: Iterable[tuple[int, Percent]]) -> int:
    steps = sorted((start, Fraction(str(percent))) for start, percent in brackets)
    starts = [start for start, _ in steps]
    if cents < 0 or len(set(starts)) != len(starts):
        raise ValueError("wrong income or brackets")
    total = Fraction(0)
    for (start, percent), end in zip(steps, starts[1:] + [cents]):
        total += max(0, min(cents, max(end, start)) - start) * percent / 100
    return _round(total)


def sales_tax(lines: Iterable[int], percent: Percent, included: bool = False) -> tuple[int, int, int]:
    total, rate = sum(lines), Fraction(str(percent))
    if included:
        net = _round(total * 100 / (100 + rate))
        return net, total - net, total
    tax = _round(total * rate / 100)
    return total, tax, total + tax


def per_line(lines: Iterable[int], percent: Percent) -> list[int]:
    exact = [line * Fraction(str(percent)) / 100 for line in lines]
    parts = [floor(tax) for tax in exact]
    order = sorted(range(len(parts)), key=lambda at: parts[at] - exact[at])
    for at in order[: _round(sum(exact, Fraction(0))) - sum(parts)]:
        parts[at] += 1
    return parts
END_OF_FILE
cat > /app/workshop/ledger.py <<'END_OF_FILE'
from collections.abc import Iterable

Line = tuple[str, int]


class Ledger:
    def __init__(self) -> None:
        self._entries: list[tuple[str, list[Line], str]] = []
        self._reversed: set[int] = set()

    def post(self, day: str, lines: Iterable[Line], note: str = "") -> int:
        every = [(account, cents) for account, cents in lines]
        if len(every) < 2 or sum(cents for _, cents in every) != 0 or not all(cents for _, cents in every):
            raise ValueError("the entry doesn't balance")
        self._entries.append((day, every, note))
        return len(self._entries)

    def balance(self, account: str, until: str | None = None) -> int:
        return sum(
            self._of(lines, account) for day, lines, _ in self._entries if until is None or day <= until
        )

    def trial(self, until: str | None = None) -> dict[str, int]:
        totals: dict[str, int] = {}
        for day, lines, _ in self._entries:
            if until is None or day <= until:
                for account, cents in lines:
                    totals[account] = totals.get(account, 0) + cents
        return {account: totals[account] for account in sorted(totals) if totals[account]}

    def reverse(self, number: int, day: str) -> int:
        if not 1 <= number <= len(self._entries) or number in self._reversed:
            raise ValueError(f"entry {number} can't be reversed")
        _, lines, note = self._entries[number - 1]
        self._reversed.add(number)
        return self.post(day, [(account, -cents) for account, cents in lines], note)

    def statement(self, account: str) -> list[tuple[str, int, int, int]]:
        rows: list[tuple[str, int, int, int]] = []
        balance = 0
        entries = [(day, number, lines) for number, (day, lines, _) in enumerate(self._entries, 1)]
        for day, number, lines in sorted(entries, key=lambda entry: entry[:2]):
            cents = self._of(lines, account)
            if cents:
                balance += cents
                rows.append((day, number, cents, balance))
        return rows

    @staticmethod
    def _of(lines: Iterable[Line], account: str) -> int:
        return sum(cents for name, cents in lines if name == account or name.startswith(account + ":"))
END_OF_FILE
cat > /app/workshop/texts.py <<'END_OF_FILE'
import re

_TAG = re.compile(r"(?<![\w#&/])#([^\W\d_][\w-]*)")


def tags_of(text: str) -> list[str]:
    return sorted({tag.lower() for tag in _TAG.findall(text)})


def title_of(text: str) -> str:
    for line in text.splitlines():
        line = re.sub(r"^\s*#{1,6}\s+", "", line).strip()
        if line and not re.fullmatch(r"#{1,6}", line):
            return line if len(line) <= 60 else line[:59] + "…"
    return "(empty)"


def rename_tag(text: str, old: str, new: str) -> str:
    return _TAG.sub(lambda found: f"#{new}" if found[1].lower() == old.lower() else found[0], text)


def links_of(text: str) -> list[int]:
    return list(dict.fromkeys(int(number) for number in re.findall(r"\[\[([0-9]+)\]\]", text)))
END_OF_FILE
cat > /app/workshop/rendering.py <<'END_OF_FILE'
from collections.abc import Iterable
from datetime import datetime, timedelta


def ago(then: str, now: str) -> str:
    before, today = datetime.fromisoformat(then), datetime.fromisoformat(now)
    seconds, days = (today - before) // timedelta(seconds=1), (today.date() - before.date()).days
    if seconds < 60:
        return "just now"
    if seconds < 3600:
        return f"{seconds // 60} min ago"
    if days == 0 or days == 1 and seconds < 12 * 3600:
        return f"{seconds // 3600} h ago"
    if days == 1:
        return "yesterday"
    return f"{days} days ago" if days < 7 else before.date().isoformat()


def table(rows: Iterable[tuple[int, str, Iterable[str], str]], width: int = 80) -> list[str]:
    rows = list(rows)
    digits = max((len(str(number)) for number, *_ in rows), default=0)
    lines = []
    for number, title, tags, when in rows:
        end = "  ".join(part for part in (" ".join(f"#{tag}" for tag in tags), when) if part)
        room = max(10, width - digits - 2 - (len(end) + 2 if end else 0))
        title = title if len(title) <= room else title[: room - 1] + "…"
        lines.append(f"{number:>{digits}}  {title:<{room}}  {end}".rstrip())
    return lines


def highlight(text: str, words: Iterable[str], start: str = "[", end: str = "]") -> str:
    low, marked = text.lower(), [False] * (len(text) + 1)
    for word in filter(None, (word.lower() for word in words)):
        at = low.find(word)
        while at >= 0:
            marked[at:at + len(word)] = [True] * len(word)
            at = low.find(word, at + 1)
    out, before = "", False
    for sign, is_marked in zip([*text, ""], marked):
        if is_marked != before:
            out += start if is_marked else end
        out, before = out + sign, is_marked
    return out
END_OF_FILE
cat > /app/workshop/ini.py <<'END_OF_FILE'
def _value(text: str) -> str:
    if len(text) < 2 or text[0] != '"' or text[-1] != '"':
        return text
    out, at, inner = "", 0, text[1:-1]
    signs = {'"': '"', "\\": "\\", "n": "\n"}
    while at < len(inner):
        if inner[at] == "\\" and at + 1 < len(inner) and inner[at + 1] in signs:
            out += signs[inner[at + 1]]
            at += 2
        else:
            out += inner[at]
            at += 1
    return out


def parse(text: str) -> dict[str, dict[str, str]]:
    result: dict[str, None] = {}
    section = ""
    raw: dict[tuple[str, str], str] = {}
    last: tuple[str, str] | None = None
    for number, line in enumerate(text.splitlines(), 1):
        bare = line.strip()
        if not bare or bare[0] in "#;":
            continue
        if line[0] in " \t" and last is not None:
            raw[last] += "\n" + bare
            continue
        if bare[0] == "[":
            if bare[-1] != "]":
                raise ValueError(f"line {number}: the section has no ]")
            section, last = bare[1:-1].strip(), None
            result.setdefault(section, None)
            continue
        places = [bare.find(sign) for sign in "=:" if sign in bare]
        if not places:
            raise ValueError(f"line {number}: neither = nor :")
        at = min(places)
        key = bare[:at].strip().lower()
        if not key:
            raise ValueError(f"line {number}: the key is empty")
        last = (section, key)
        if last in raw:
            raise ValueError(f"line {number}: {key} is there twice")
        raw[last] = bare[at + 1:].strip()
    done: dict[str, dict[str, str]] = {name: {} for name in result}
    for (section, key), value in raw.items():
        done.setdefault(section, {})[key] = _value(value)
    return done
END_OF_FILE
cat > /app/workshop/durations.py <<'END_OF_FILE'
import re

_UNITS = {"w": 604800, "d": 86400, "h": 3600, "m": 60, "s": 1, "ms": 0.001}
_PART = re.compile(r"\s*(\d+(?:\.\d+)?)\s*(ms|w|d|h|m|s)", re.IGNORECASE)


def parse_duration(text: str) -> float:
    rest = text.strip()
    sign = -1 if rest.startswith("-") else 1
    rest = rest[1:] if sign < 0 else rest
    if re.fullmatch(r"\d+(\.\d+)?", rest):
        return sign * float(rest)
    total, order, at, had_fraction = 0.0, -1, 0, False
    names = list(_UNITS)
    while at < len(rest):
        found = _PART.match(rest, at)
        if not found or had_fraction:
            raise ValueError(f"not a duration: {text!r}")
        place = names.index(found[2].lower())
        if place <= order:
            raise ValueError(f"the units are out of order: {text!r}")
        order, at = place, found.end()
        had_fraction = "." in found[1]
        total += float(found[1]) * _UNITS[names[place]]
    if order < 0:
        raise ValueError(f"not a duration: {text!r}")
    return sign * total


def format_duration(seconds: float) -> str:
    left = int(abs(seconds) * 1000 + 0.5)
    parts = []
    for name, size in [("d", 86400000), ("h", 3600000), ("m", 60000), ("s", 1000), ("ms", 1)]:
        count, left = divmod(left, size)
        if count:
            parts.append(f"{count}{name}")
    if not parts:
        return "0s"
    return ("-" if seconds < 0 else "") + " ".join(parts)
END_OF_FILE
cat > /app/workshop/versions.py <<'END_OF_FILE'
import re

Version = tuple[int, int, int, tuple[int | str, ...], str]


_FORM = re.compile(
    r"v?(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)"
    r"(?:-([0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*))?(?:\+([0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*))?"
)


def parse_version(text: str) -> Version:
    found = _FORM.fullmatch(text)
    if not found:
        raise ValueError(f"not a version: {text!r}")
    pre: list[int | str] = []
    for part in found[4].split(".") if found[4] else []:
        if part.isdigit():
            if len(part) > 1 and part[0] == "0":
                raise ValueError(f"not a version: {text!r}")
            pre.append(int(part))
        else:
            pre.append(part)
    return int(found[1]), int(found[2]), int(found[3]), tuple(pre), found[5] or ""


def _key(version: Version) -> tuple[int, int, int, bool, tuple[tuple[int, int, str], ...]]:
    major, minor, patch, pre, _ = version
    parts = tuple((0, part, "") if isinstance(part, int) else (1, 0, part) for part in pre)
    return (major, minor, patch, not pre, parts)


def compare(a: str, b: str) -> int:
    one, two = _key(parse_version(a)), _key(parse_version(b))
    return (one > two) - (one < two)


def satisfies(version: str, wanted: str) -> bool:
    parsed = parse_version(version)
    key, conditions = _key(parsed), wanted.split()
    if not conditions:
        raise ValueError("no condition")
    named, fits = False, True
    for condition in conditions:
        if condition == "*":
            continue
        found = re.fullmatch(r"(>=|<=|>|<|=|\^|~)?(.*)", condition)
        assert found
        limit = parse_version(found[2])
        low, sign = _key(limit), found[1] or "="
        named |= bool(limit[3]) and limit[:3] == parsed[:3]
        if sign in "^~":
            major, minor, patch = limit[:3]
            if sign == "~" or (major == 0 and minor > 0):
                top = (major, minor + 1, 0)
            elif major > 0:
                top = (major + 1, 0, 0)
            else:
                top = (0, 0, patch + 1)
            fits &= low <= key and parsed[:3] < top
        else:
            fits &= {">=": key >= low, "<=": key <= low, ">": key > low, "<": key < low, "=": key == low}[sign]
    return fits and (not parsed[3] or named)
END_OF_FILE
cat > /app/workshop/slugs.py <<'END_OF_FILE'
import re
import unicodedata
from collections.abc import Container

_MORE = {"ß": "ss", "æ": "ae", "Æ": "ae", "ø": "o", "Ø": "o"}


def slugify(text: str, max_length: int | None = None) -> str:
    text = "".join(_MORE.get(letter, letter) for letter in text)
    text = unicodedata.normalize("NFKD", text)
    text = "".join(letter for letter in text if not unicodedata.combining(letter)).lower()
    slug = re.sub(r"[^a-z0-9]+", "-", text).strip("-")
    if max_length is not None and len(slug) > max_length:
        cut = slug[: max_length + 1].rfind("-")
        slug = slug[:cut] if cut > 0 else slug[:max_length]
    return slug or "n-a"


def unique_slug(text: str, taken: Container[str]) -> str:
    base = slugify(text)
    slug, number = base, 1
    while slug in taken:
        number += 1
        slug = f"{base}-{number}"
    return slug
END_OF_FILE
cat > /app/workshop/wrapping.py <<'END_OF_FILE'
def wrap(text: str, width: int) -> list[str]:
    if width < 1:
        raise ValueError("width must be at least 1")
    lines: list[str] = []
    line = ""
    for word in text.split():
        if line and len(line) + 1 + len(word) <= width:
            line += " " + word
            continue
        if line:
            lines.append(line)
        while len(word) > width:
            lines.append(word[:width])
            word = word[width:]
        line = word
    if line:
        lines.append(line)
    return lines


def justify(text: str, width: int) -> list[str]:
    lines = wrap(text, width)
    done = []
    for line in lines[:-1]:
        words = line.split()
        gaps = len(words) - 1
        if gaps:
            spaces = width - sum(map(len, words))
            each, more = divmod(spaces, gaps)
            line = "".join(
                word + " " * (each + (at < more)) for at, word in enumerate(words[:-1])
            ) + words[-1]
        done.append(line)
    return done + lines[-1:]
END_OF_FILE
cat > /app/workshop/distance.py <<'END_OF_FILE'
from collections.abc import Iterable


def distance(a: str, b: str) -> int:
    before: list[int] = []
    last = list(range(len(b) + 1))
    for i, x in enumerate(a, 1):
        row = [i]
        for j, y in enumerate(b, 1):
            best = min(last[j] + 1, row[j - 1] + 1, last[j - 1] + (x != y))
            if i > 1 and j > 1 and x == b[j - 2] and a[i - 2] == y:
                best = min(best, before[j - 2] + 1)
            row.append(best)
        before, last = last, row
    return last[-1]


def closest(word: str, choices: Iterable[str], most: int = 2) -> list[str]:
    word = word.lower()
    found = []
    for at, choice in enumerate(choices):
        if abs(len(choice) - len(word)) > most:
            continue
        far = distance(word, choice.lower())
        if far <= most:
            found.append((far, at, choice))
    return [choice for _, _, choice in sorted(found)]
END_OF_FILE
cat > /app/workshop/roman.py <<'END_OF_FILE'
_SIGNS = [
    (1000, "M"), (900, "CM"), (500, "D"), (400, "CD"), (100, "C"), (90, "XC"),
    (50, "L"), (40, "XL"), (10, "X"), (9, "IX"), (5, "V"), (4, "IV"), (1, "I"),
]


def to_roman(number: int) -> str:
    if type(number) is not int or not 1 <= number <= 3999:
        raise ValueError(f"no Roman numeral for {number!r}")
    text = ""
    for value, sign in _SIGNS:
        count, number = divmod(number, value)
        text += sign * count
    return text


def from_roman(text: str) -> int:
    capital = text.upper()
    number, rest = 0, capital
    for value, sign in _SIGNS:
        while rest.startswith(sign):
            number += value
            rest = rest[len(sign):]
    if rest or not 1 <= number <= 3999 or to_roman(number) != capital:
        raise ValueError(f"not a Roman numeral: {text!r}")
    return number
END_OF_FILE
cat > /app/workshop/tables.py <<'END_OF_FILE'
from collections.abc import Iterable


def render(rows: Iterable[Iterable[object]], header: Iterable[object] | None = None, align: str | None = None) -> str:
    table = [["" if cell is None else str(cell) for cell in row] for row in rows]
    if header is not None:
        table.insert(0, [str(name) for name in header])
    if not table:
        return ""
    count = max(map(len, table))
    table = [row + [""] * (count - len(row)) for row in table]
    align = (align or "").ljust(count, "l")
    if set(align) - set("lrc"):
        raise ValueError(f"unknown alignment in {align!r}")
    widths = [max(len(row[at]) for row in table) for at in range(count)]
    if header is not None:
        table.insert(1, ["-" * width for width in widths])

    def cell(text: str, width: int, how: str) -> str:
        if how == "r":
            return text.rjust(width)
        if how == "c":
            left = (width - len(text)) // 2
            return (" " * left + text).ljust(width)
        return text.ljust(width)

    return "\n".join(
        "  ".join(cell(*parts) for parts in zip(row, widths, align)).rstrip() for row in table
    )
END_OF_FILE
cat > /app/workshop/cards.py <<'END_OF_FILE'
import re


def _digits(text: str) -> str | None:
    if not re.fullmatch(r"[0-9]+(?:(?: [0-9]+)*|(?:-[0-9]+)*)", text):
        return None
    digits = re.sub(r"[ -]", "", text)
    if not 12 <= len(digits) <= 19:
        return None
    total = 0
    for at, digit in enumerate(reversed(digits)):
        value = int(digit) * (1 + at % 2)
        total += value - 9 if value > 9 else value
    return digits if total % 10 == 0 else None


def is_card(text: str) -> bool:
    return _digits(text) is not None


def brand(text: str) -> str | None:
    digits = _digits(text)
    if digits is None:
        return None
    size, two, three, four = len(digits), int(digits[:2]), int(digits[:3]), int(digits[:4])
    if digits[0] == "4" and size in (13, 16, 19):
        return "visa"
    if size == 16 and (51 <= two <= 55 or 2221 <= four <= 2720):
        return "mastercard"
    if size == 15 and two in (34, 37):
        return "amex"
    if size == 16 and (four == 6011 or two == 65 or 644 <= three <= 649):
        return "discover"
    return None


def mask(text: str) -> str:
    digits = _digits(text)
    if digits is None:
        raise ValueError("not a card number")
    hidden = len(digits) - 4
    out = ""
    for letter in text:
        if letter.isdigit() and hidden:
            letter, hidden = "*", hidden - 1
        out += letter
    return out
END_OF_FILE
cat > /app/workshop/books.py <<'END_OF_FILE'
import re


def _bare(text: str) -> str | None:
    if not re.fullmatch(r"(?:[0-9][ -]?){9}[0-9Xx]|(?:[0-9][ -]?){12}[0-9]", text):
        return None
    bare = re.sub(r"[ -]", "", text).upper()
    if len(bare) == 10:
        total = sum((10 - at) * (10 if sign == "X" else int(sign)) for at, sign in enumerate(bare))
        return bare if total % 11 == 0 else None
    if bare[:3] not in ("978", "979"):
        return None
    return bare if bare[-1] == _last13(bare[:12]) else None


def _last13(twelve: str) -> str:
    total = sum(int(digit) * (3 if at % 2 else 1) for at, digit in enumerate(twelve))
    return str(-total % 10)


def is_isbn(text: str) -> bool:
    return _bare(text) is not None


def to_isbn13(text: str) -> str:
    bare = _bare(text)
    if bare is None:
        raise ValueError(f"not an ISBN: {text!r}")
    if len(bare) == 13:
        return bare
    return "978" + bare[:9] + _last13("978" + bare[:9])


def to_isbn10(text: str) -> str:
    bare = _bare(text)
    if bare is None or bare.startswith("979") and len(bare) == 13:
        raise ValueError(f"no ISBN-10: {text!r}")
    if len(bare) == 10:
        return bare
    total = sum((10 - at) * int(digit) for at, digit in enumerate(bare[3:12]))
    last = -total % 11
    return bare[3:12] + ("X" if last == 10 else str(last))
END_OF_FILE
cat > /app/workshop/accounts.py <<'END_OF_FILE'
import re

_SIZES = {"DE": 22, "FR": 27, "GB": 22, "NL": 18, "ES": 24, "CH": 21, "NO": 15, "BE": 16}


def _rest(text: str) -> int:
    turned = text[4:] + text[:4]
    return int("".join(str(int(sign, 36)) for sign in turned)) % 97


def _bare(text: str) -> str | None:
    if not re.fullmatch(r"[A-Za-z0-9]+(?: [A-Za-z0-9]+)*", text):
        return None
    bare = text.replace(" ", "").upper()
    if not re.fullmatch(r"[A-Z]{2}[0-9]{2}[A-Z0-9]{11,30}", bare):
        return None
    if len(bare) != _SIZES.get(bare[:2], len(bare)) or _rest(bare) != 1:
        return None
    return bare


def is_iban(text: str) -> bool:
    return _bare(text) is not None


def format_iban(text: str) -> str:
    bare = _bare(text)
    if bare is None:
        raise ValueError("not an IBAN")
    return " ".join(bare[at:at + 4] for at in range(0, len(bare), 4))


def make_iban(country: str, account: str) -> str:
    country, account = country.upper(), account.replace(" ", "").upper()
    check = 98 - _rest(f"{country}00{account}")
    made = f"{country}{check:02}{account}"
    if _bare(made) is None:
        raise ValueError("no IBAN can be made of this")
    return made
END_OF_FILE
cat > /app/workshop/addresses.py <<'END_OF_FILE'
import re
from collections.abc import Iterable


def parse_ipv4(text: str) -> int:
    parts = text.split(".")
    if len(parts) != 4 or not all(re.fullmatch(r"0|[1-9][0-9]{0,2}", part) for part in parts):
        raise ValueError(f"not an address: {text!r}")
    number = 0
    for part in parts:
        if int(part) > 255:
            raise ValueError(f"not an address: {text!r}")
        number = number * 256 + int(part)
    return number


def format_ipv4(number: int) -> str:
    if not 0 <= number < 2**32:
        raise ValueError("out of range")
    return ".".join(str(number >> shift & 255) for shift in (24, 16, 8, 0))


def _network(text: str) -> tuple[int, int]:
    address, slash, size = text.partition("/")
    if slash and not re.fullmatch(r"0|[1-9][0-9]?", size):
        raise ValueError(f"not a network: {text!r}")
    start, length = parse_ipv4(address), int(size) if slash else 32
    if length > 32 or start % 2 ** (32 - length):
        raise ValueError(f"not a network: {text!r}")
    return start, length


def in_network(address: str, network: str) -> bool:
    start, length = _network(network)
    return parse_ipv4(address) >> (32 - length) == start >> (32 - length)


def merge(networks: Iterable[str]) -> list[str]:
    kept: list[tuple[int, int]] = []
    for start, length in sorted({_network(network) for network in networks}):
        if kept and start < kept[-1][0] + 2 ** (32 - kept[-1][1]):
            continue
        kept.append((start, length))
        while len(kept) > 1:
            (first, one), (second, two) = kept[-2:]
            if one != two or first % 2 ** (33 - one) or second != first + 2 ** (32 - one):
                break
            kept[-2:] = [(first, one - 1)]
    return [f"{format_ipv4(start)}/{length}" for start, length in kept]
END_OF_FILE
cat > /app/workshop/passwords.py <<'END_OF_FILE'
from collections.abc import Iterable, Sequence


def _longest(codes: Sequence[int], step: int) -> int:
    best = now = 1
    for before, after in zip(codes, codes[1:]):
        now = now + 1 if after - before == step else 1
        best = max(best, now)
    return best if codes else 0


def _has_run(low: str) -> bool:
    parts: list[list[int]] = []
    part: list[int] = []
    kind: str | None = None
    for letter in low:
        this = "digit" if letter in "0123456789" else "letter" if "a" <= letter <= "z" else None
        if this != kind or this is None:
            parts.append(part)
            part = []
        kind = this
        if this:
            part.append(ord(letter))
    parts.append(part)
    return any(_longest(part, step) >= 4 for part in parts for step in (1, -1))


def problems(password: str, name: str = "", forbidden: Iterable[str] = ()) -> list[str]:
    low, name = password.lower(), name.lower()
    checks = {
        "short": len(password) < 10,
        "long": len(password.encode("utf-8")) > 72,
        "case": password == password.lower() or password == password.upper(),
        "digit": not any(digit in password for digit in "0123456789"),
        "name": len(name) >= 3 and (name in low or name[::-1] in low),
        "repeat": _longest([ord(letter) for letter in password], 0) >= 4,
        "run": _has_run(low),
        "forbidden": low in {word.lower() for word in forbidden},
    }
    return [name for name, is_wrong in checks.items() if is_wrong]
END_OF_FILE
cat > /app/workshop/names.py <<'END_OF_FILE'
import re

_PART = r"[A-Za-z0-9](?:[A-Za-z0-9-]{0,61}[A-Za-z0-9])?"
_HOST = re.compile(rf"{_PART}(?:\.{_PART})*")
_WORD = r"[A-Za-z0-9!#$%&'*+/=?^_`{|}~-]+"
_BEFORE = re.compile(rf"{_WORD}(?:\.{_WORD})*")
_DOUBLE = {"co.uk", "com.au", "co.jp", "com.br"}


def is_host(text: str) -> bool:
    text = text.removesuffix(".")
    if len(text) > 253 or not _HOST.fullmatch(text):
        return False
    return re.fullmatch(r"[0-9]+", text.rpartition(".")[2]) is None


def is_email(text: str) -> bool:
    if text.count("@") != 1 or len(text) > 254:
        return False
    before, _, host = text.partition("@")
    if len(before) > 64 or not _BEFORE.fullmatch(before):
        return False
    return "." in host and not host.endswith(".") and is_host(host)


def split_host(text: str) -> tuple[str, str]:
    if not is_host(text):
        raise ValueError(f"not a host: {text!r}")
    parts = text.removesuffix(".").lower().split(".")
    count = 3 if ".".join(parts[-2:]) in _DOUBLE else 2
    if len(parts) < count:
        raise ValueError(f"no domain in {text!r}")
    return ".".join(parts[:-count]), ".".join(parts[-count:])
END_OF_FILE
cat > /app/workshop/limits.py <<'END_OF_FILE'
from collections import deque
from collections.abc import Callable


class Bucket:
    def __init__(self, rate: float, size: float, clock: Callable[[], float]) -> None:
        if rate <= 0 or size < 1:
            raise ValueError("rate and size must be above zero")
        self._rate, self._size, self._clock = rate, size, clock
        self._left, self._last = size, clock()

    def _fill(self) -> None:
        now = self._clock()
        self._left = min(self._size, self._left + max(0, now - self._last) * self._rate)
        self._last = max(now, self._last)

    def take(self, count: float = 1) -> bool:
        self._fill()
        if self._left + 1e-9 < count:
            return False
        self._left -= count
        return True

    def wait(self, count: float = 1) -> float | None:
        self._fill()
        if count > self._size:
            return None
        return max(0, (count - self._left) / self._rate)


class Window:
    def __init__(self, limit: int, seconds: float, clock: Callable[[], float]) -> None:
        self._limit, self._seconds, self._clock = limit, seconds, clock
        self._calls: deque[float] = deque()

    def take(self) -> bool:
        now = self._clock()
        while self._calls and self._calls[0] <= now - self._seconds:
            self._calls.popleft()
        if len(self._calls) >= self._limit:
            return False
        self._calls.append(now)
        return True


def backoff(attempt: int, base: float = 1, most: float = 60, random: Callable[[], float] | None = None) -> float:
    if attempt < 1:
        raise ValueError("tries count from 1")
    wait = base
    for _ in range(attempt - 1):
        if wait >= most or wait == 0:
            break
        wait *= 2
    wait = min(wait, most)
    return wait * random() if random else wait
END_OF_FILE
cat > /app/workshop/joining.py <<'END_OF_FILE'
import heapq
from collections.abc import Iterable, Iterator


def merge_logs(*logs: Iterable[tuple[float, str]]) -> Iterator[tuple[float, str]]:
    return heapq.merge(*logs, key=lambda entry: entry[0])


def join_lines(lines: Iterable[str]) -> Iterator[str]:
    message: str | None = None
    for line in lines:
        line = line.rstrip("\r\n")
        if not line.strip():
            continue
        if message is not None and line.startswith((" ", "\t", "Caused by:", "Traceback")):
            message += "\n" + line
            continue
        if message is not None:
            yield message
        message = line
    if message is not None:
        yield message


def shorten(lines: Iterable[str], most: int = 3) -> Iterator[str]:
    def rest(more: int) -> str:
        return f"(repeated {more} more time{'' if more == 1 else 's'})"

    before: str | None = None
    count = 0
    for line in lines:
        if count and line == before:
            count += 1
        else:
            if count > most:
                yield rest(count - most)
            before, count = line, 1
        if count <= most:
            yield line
    if count > most:
        yield rest(count - most)
END_OF_FILE
cat > /app/workshop/coupons.py <<'END_OF_FILE'
from collections.abc import Iterable, Mapping

Coupon = tuple[str, int]


class CouponError(ValueError):
    pass


class Coupons:
    """Codes and who used them. A coupon is ("percent", 10) or ("cents", 500)."""

    def __init__(self, coupons: Mapping[str, Coupon]) -> None:
        self._coupons = {self._name(code): coupon for code, coupon in coupons.items()}
        self._used: set[tuple[str, str]] = set()

    @staticmethod
    def _name(code: str) -> str:
        return code.strip().upper()

    def discount(self, person: str, total: int, codes: Iterable[str]) -> int:
        """What the codes take off. Marks them as used when all of them are good."""
        names: list[str] = []
        left = total
        for code in codes:
            name = self._name(code)
            if name not in self._coupons:
                raise CouponError(f"{code} is unknown")
            if (person, name) in self._used or name in names:
                raise CouponError(f"{code} was used already")
            names.append(name)
            kind, value = self._coupons[name]
            left -= left * value // 100 if kind == "percent" else min(value, left)
        self._used.update((person, name) for name in names)
        return total - left
END_OF_FILE
cat > /app/workshop/stock.py <<'END_OF_FILE'
from collections.abc import Mapping


class OutOfStock(Exception):
    pass


class Stock:
    def __init__(self, counts: Mapping[str, int]) -> None:
        self._counts = dict(counts)
        self._held: dict[str, dict[str, int]] = {}

    def free(self, sku: str, but: str | None = None) -> int:
        """How many nobody has set aside, not counting what the order `but` holds."""
        held = sum(items.get(sku, 0) for order, items in self._held.items() if order != but)
        return self._counts.get(sku, 0) - held

    def reserve(self, order: str, items: Mapping[str, int]) -> None:
        for sku, count in items.items():
            if self.free(sku, but=order) < count:
                raise OutOfStock(sku)
        self._held[order] = dict(items)

    def release(self, order: str) -> None:
        del self._held[order]

    def ship(self, order: str) -> None:
        for sku, count in self._held.pop(order).items():
            self._counts[sku] -= count
END_OF_FILE
cat > /app/workshop/shipping.py <<'END_OF_FILE'
FREE_FROM = 5000

#: Up to this many grams, for so many cents.
STEPS = {
    "home": [(500, 295), (2000, 495), (5000, 695), (10000, 995)],
    "islands": [(500, 595), (2000, 995), (5000, 1595)],
    "world": [(500, 1295), (2000, 2495)],
}


def price(zone: str, grams: int, total: int = 0) -> int:
    """What shipping costs for a parcel of so many grams in an order over `total` cents."""
    steps = STEPS[zone]
    if grams <= 0:
        raise ValueError("a parcel weighs something")
    if zone == "home" and total >= FREE_FROM:
        return 0
    largest, dearest = steps[-1]
    full, rest = divmod(grams, largest)
    cost = full * dearest
    if rest:
        cost += next(cents for limit, cents in steps if rest <= limit)
    return cost
END_OF_FILE
cat > /app/workshop/reviews.py <<'END_OF_FILE'
from fractions import Fraction
from math import floor


class Reviews:
    def __init__(self) -> None:
        self._stars: dict[str, dict[str, int]] = {}

    def rate(self, product: str, person: str, stars: int) -> None:
        if type(stars) is not int or not 1 <= stars <= 5:
            raise ValueError("stars go from 1 to 5")
        self._stars.setdefault(product, {})[person] = stars

    def average(self, product: str) -> float | None:
        stars = self._stars.get(product)
        if not stars:
            return None
        return floor(Fraction(sum(stars.values()), len(stars)) * 10 + Fraction(1, 2)) / 10

    def best(self, count: int) -> list[str]:
        def rank(product: str) -> tuple[Fraction, int, str]:
            stars = self._stars[product].values()
            return -Fraction(sum(stars) + 5 * 3, len(stars) + 5), -len(stars), product

        return sorted(self._stars, key=rank)[:count]
END_OF_FILE
cat > /app/workshop/invoices.py <<'END_OF_FILE'
from collections.abc import Iterable
from datetime import date

Line = tuple[int, int, int]


class Invoices:
    def __init__(self) -> None:
        self._lines: dict[str, list[Line]] = {}
        self._last: dict[int, int] = {}

    def create(self, day: date, lines: Iterable[Line]) -> str:
        every = list(lines)
        if not every:
            raise ValueError("an invoice has at least one line")
        count = self._last.get(day.year, 0) + 1
        self._last[day.year] = count
        number = f"{day.year}-{count:05}"
        self._lines[number] = every
        return number

    def listing(self, year: int) -> list[str]:
        return [number for number in self._lines if number.startswith(f"{year}-")]

    def total(self, number: str) -> int:
        whole = 0
        for price, count, percent in self._lines[number]:
            net = price * count
            whole += net + (net * percent * 2 + 100) // 200
        return whole
END_OF_FILE
