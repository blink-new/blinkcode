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
