"""Writes the job `untyped-house`: seventy-two modules without a single type hint get theirs.

    python bench/swarm/make/untyped.py

The modules, what is written about them and their tests come from the smaller jobs beside it. The hints of the
solution stand below and in `more_hints.py`, with uses that have to pass and wrong ones that have to be noticed.
"""

from __future__ import annotations

import json
import re
from pathlib import Path

import more_hints
from around import LARGE, MARK, around, write

TASKS = Path(__file__).resolve().parents[1] / "tasks"
JOB = LARGE / "untyped-house"

POINT = "Point = tuple[float, float]"
FROM = {
    "geometry": ("segments", "polygons", "hulls", "circles", "transforms"),
    "graphs": ("order", "paths", "groups", "trees", "matching", "ranking"),
    "matrix": ("basics", "solving", "grids", "sums", "squares"),
    "measures": ("units", "amounts", "scaling", "nutrition", "timers"),
    "planning": ("rooms", "cron", "projects"),
}

# module: (what its document says of the kinds of things, lines before the code, the heads of its functions,
#          other changes, uses that are right, uses that are wrong)
HINTS: dict[str, tuple[str, str, str, list[tuple[str, str]], str, str]] = {
    "segments": (
        "A point is a tuple of two floats.",
        POINT,
        """
def length(a: Point, b: Point) -> float:
def distance_to(point: Point, a: Point, b: Point) -> float:
def _cross(o: Point, a: Point, b: Point) -> float:
def crossing(a: Point, b: Point, c: Point, d: Point) -> Point | None:
""",
        [],
        """
far: float = length((0, 0), (3, 4.5)) + distance_to((1, 1), (0, 0), (2, 0))
place = crossing((0, 0), (2, 2), (0, 2), (2, 0))
if place is not None:
    x: float = place[0] + place[1]
""",
        """
length((0, 0), (1, 2, 3))
length("a", (0, 0))
near: int = length((0, 0), (1, 1))
crossing((0, 0), (1, 1), (0, 1), (1, 0))[0]
""",
    ),
    "polygons": (
        "A point is a tuple of two floats, and the corners are a sequence of points.",
        "from collections.abc import Sequence\n\n" + POINT,
        """
def _edges(corners: Sequence[Point]) -> list[tuple[Point, Point]]:
def _double(corners: Sequence[Point]) -> float:
def area(corners: Sequence[Point]) -> float:
def perimeter(corners: Sequence[Point]) -> float:
def centroid(corners: Sequence[Point]) -> Point:
def contains(corners: Sequence[Point], point: Point) -> bool:
def is_convex(corners: Sequence[Point]) -> bool:
""",
        [("    x = y = 0\n", "    x = y = 0.0\n"), ("    sign, turned = 0, 0\n", "    sign, turned = 0.0, 0\n")],
        """
square: list[tuple[int, int]] = [(0, 0), (2, 0), (2, 2), (0, 2)]
size: float = area(square) + perimeter(((0, 0), (1, 0), (0, 1)))
middle: tuple[float, float] = centroid(square)
fine: bool = contains(square, (1, 0.5)) and is_convex(square)
""",
        """
area([1, 2, 3])
contains([(0, 0), (1, 0), (0, 1)], 1)
flag: str = is_convex([(0, 0), (1, 0), (0, 1)])
centroid([(0, 0), (1, 0), (0, 1)]).x
""",
    ),
    "hulls": (
        "A point is a tuple of two floats. Points can be anything that can be gone through once.",
        "from collections.abc import Iterable\n\n" + POINT,
        """
def _cross(o: Point, a: Point, b: Point) -> float:
def hull(points: Iterable[Point]) -> list[Point]:
def half(order: list[Point]) -> list[Point]:
def diameter(points: Iterable[Point]) -> float:
def smallest_box(points: Iterable[Point]) -> tuple[float, float, float, float]:
""",
        [
            ("    points = sorted({tuple(point) for point in points})\n", "    points = sorted({(x, y) for x, y in points})\n"),
            ("        chain = []\n", "        chain: list[Point] = []\n"),
            ("    count, at, best = len(around), 1, 0\n", "    count, at, best = len(around), 1, 0.0\n"),
        ],
        """
dots: set[tuple[int, int]] = {(0, 0), (1, 5), (3, 3)}
first: tuple[float, float] = hull((x, x * x) for x in range(5))[0]
wide: float = diameter(dots)
left, low, right, high = smallest_box(dots)
span: float = right - left + high - low
""",
        """
hull([1, 2])
hull([(0, 0)]).add((1, 1))
a, b = smallest_box([(0, 0)])
name: str = diameter([(0, 0)])
""",
    ),
    "circles": (
        "A point is a tuple of two floats, a circle one of three.",
        POINT + "\nCircle = tuple[float, float, float]",
        """
def overlap(a: Circle, b: Circle) -> float:
def meet(a: Circle, b: Circle) -> list[Point]:
def around(a: Point, b: Point, c: Point) -> Circle:
def tangents(point: Point, circle: Circle) -> list[Point]:
""",
        [],
        """
shared: float = overlap((0, 0, 1), (1, 0, 1.5))
points: list[tuple[float, float]] = meet((0, 0, 1), (1, 0, 1)) + tangents((5, 5), (0, 0, 1))
x, y, r = around((0, 0), (1, 0), (0, 1))
sum_of_all: float = x + y + r
""",
        """
overlap((0, 0), (1, 1))
meet((0, 0, 1), (1, 0, 1)).x
around((0, 0, 1), (1, 0, 1), (0, 1, 1))
p, q = around((0, 0), (1, 0), (0, 1))
""",
    ),
    "transforms": (
        "A transform is a tuple of exactly six floats, a point one of two. Points can be anything that can be gone "
        "through once.",
        "from collections.abc import Iterable\n\n" + POINT + "\nTransform = tuple[float, float, float, float, float, float]",
        """
def move(dx: float, dy: float) -> Transform:
def scale(sx: float, sy: float | None = None) -> Transform:
def rotate(degrees: float, center: Point = (0, 0)) -> Transform:
def chain(*transforms: Transform) -> Transform:
def apply(transform: Transform, points: Iterable[Point]) -> list[Point]:
def inverse(transform: Transform) -> Transform:
def parse(text: str) -> Transform:
def _made(name: str, numbers: list[float]) -> Transform:
""",
        [
            (
                "    quarter = {0: (1, 0), 90: (0, 1), 180: (-1, 0), 270: (0, -1)}.get(degrees % 360)\n",
                "    quarters: dict[float, Point] = {0: (1, 0), 90: (0, 1), 180: (-1, 0), 270: (0, -1)}\n"
                "    quarter = quarters.get(degrees % 360)\n",
            ),
            ("    result = (1, 0, 0, 1, 0, 0)\n", "    result: Transform = (1, 0, 0, 1, 0, 0)\n"),
            ("    found, at = [], 0\n", "    found: list[Transform] = []\n    at = 0\n"),
            (
                "        return rotate(numbers[0], tuple(numbers[1:]) or (0, 0))\n    return scale(*numbers) if name == \"scale\" else tuple(numbers)",
                "        return rotate(numbers[0], (numbers[1], numbers[2]) if len(numbers) > 1 else (0, 0))\n"
                "    if name == \"scale\":\n        return scale(*numbers)\n    a, b, c, d, e, f = numbers\n    return a, b, c, d, e, f",
            ),
        ],
        """
both: tuple[float, float, float, float, float, float] = chain(move(1, 2.5), scale(2), rotate(45, (1, 1)))
there: list[tuple[float, float]] = apply(inverse(both), ((x, 0) for x in range(3)))
a, b, c, d, e, f = parse("translate(10,20) scale(2)")
total: float = a + b + c + d + e + f
""",
        """
move(1)
scale("2")
chain([move(1, 2)])
apply(move(1, 2), (0, 0))
g, h = parse("scale(2)")
""",
    ),
    "order": (
        "A task is a text. What a task needs can be anything that can be gone through.",
        "from collections.abc import Iterable, Mapping",
        """
def __init__(self, circle: list[str]) -> None:
def _read(needs: Mapping[str, Iterable[str]]) -> tuple[dict[str, set[str]], dict[str, list[str]]]:
def _circle(waits: Mapping[str, set[str]]) -> list[str]:
def order(needs: Mapping[str, Iterable[str]]) -> list[str]:
def stages(needs: Mapping[str, Iterable[str]]) -> list[list[str]]:
""",
        [
            ("    opens = {task: [] for task in waits}\n", "    opens: dict[str, list[str]] = {task: [] for task in waits}\n"),
            ("    node, path = min(waits), []\n    seen = {}\n", "    node = min(waits)\n    path: list[str] = []\n    seen: dict[str, int] = {}\n"),
            ("    now, found = sorted(task for task, first in waits.items() if not first), []\n", "    now = sorted(task for task, first in waits.items() if not first)\n    found: list[list[str]] = []\n"),
        ],
        """
needs: dict[str, set[str]] = {"bake": {"mix"}, "mix": set()}
last: str = order(needs)[-1]
early: str = stages({"a": ["b"], "b": ()})[0][0]
try:
    order({"a": ["a"]})
except CircleError as error:
    start: str = error.circle[0]
""",
        """
order(["a"])
stages({"a": []})[0].upper()
number: int = order({"a": []})[0]
CircleError(5)
""",
    ),
    "paths": (
        "A node is a text and a weight a float. `steps` gives whole numbers.",
        "from collections.abc import Mapping\n\nGraph = Mapping[str, Mapping[str, float]]",
        """
def _check(graph: Graph, *nodes: str) -> None:
def _from(graph: Graph, start: str) -> dict[str, tuple[float, int]]:
def shortest(graph: Graph, start: str, end: str) -> tuple[float, list[str]] | None:
def distances(graph: Graph, start: str) -> dict[str, float]:
def steps(graph: Graph, start: str) -> dict[str, int]:
""",
        [
            ("    best, waiting = {}, [(0, 0, start)]\n", "    best: dict[str, tuple[float, int]] = {}\n    waiting: list[tuple[float, int, str]] = [(0, 0, start)]\n"),
            ("    turned = {}\n", "    turned: dict[str, dict[str, float]] = {}\n"),
            ("    return distances({node: dict.fromkeys(around, 1) for node, around in graph.items()}, start)", "    plain = {node: dict.fromkeys(around, 1) for node, around in graph.items()}\n    return {node: count for node, (_, count) in _from(plain, start).items()}"),
        ],
        """
roads: dict[str, dict[str, int]] = {"a": {"b": 2}, "b": {}}
way = shortest(roads, "a", "b")
if way is not None:
    far: float = way[0]
    first: str = way[1][0]
most: float = max(distances({"a": {"b": 0.5}}, "a").values())
count: int = steps(roads, "a")["b"]
""",
        """
shortest({"a": {"b": 1}}, "a", "b")[0]
distances({"a": {"b": 1}}, 1)
distances({"a": ["b"]}, "a")
name: str = steps({"a": {"b": 1}}, "a")["b"]
""",
    ),
    "groups": (
        "A node is a text, an edge a tuple of two. Edges, nodes and neighbours can be anything that can be gone through "
        "once.",
        "from collections.abc import Iterable, Iterator, Mapping\n\nEdge = tuple[str, str]",
        """
def _sorted(groups: Iterable[Iterable[str]]) -> list[list[str]]:
def _around(edges: Iterable[Edge], nodes: Iterable[str] = ()) -> dict[str, list[tuple[str, int]]]:
def components(edges: Iterable[Edge], nodes: Iterable[str] = ()) -> list[list[str]]:
def strong(graph: Mapping[str, Iterable[str]]) -> list[list[str]]:
def bridges(edges: Iterable[Edge]) -> list[Edge]:
""",
        [
            ("    around = {node: [] for node in nodes}\n", "    around: dict[str, list[tuple[str, int]]] = {node: [] for node in nodes}\n"),
            ("    around, seen, groups = _around(edges, nodes), set(), []\n", "    around = _around(edges, nodes)\n    seen: set[str] = set()\n    groups: list[list[str]] = []\n"),
            ("    behind = {node: [] for node in ahead}\n", "    behind: dict[str, list[str]] = {node: [] for node in ahead}\n"),
            ("    seen, ended = set(), []\n", "    seen: set[str] = set()\n    ended: list[str] = []\n"),
            (
                "            other = next((other for other in rest if other not in seen), None)\n"
                "            if other is None:\n                ended.append(node)\n                stack.pop()\n"
                "            else:\n                seen.add(other)\n                stack.append((other, iter(ahead[other])))\n",
                "            ahead_of = next((other for other in rest if other not in seen), None)\n"
                "            if ahead_of is None:\n                ended.append(node)\n                stack.pop()\n"
                "            else:\n                seen.add(ahead_of)\n                stack.append((ahead_of, iter(ahead[ahead_of])))\n",
            ),
            ("    placed, groups = set(), []\n", "    placed: set[str] = set()\n    groups: list[list[str]] = []\n"),
            ("    around, when, low, found = _around(edges), {}, {}, []\n", "    around = _around(edges)\n    when: dict[str, int] = {}\n    low: dict[str, int] = {}\n    found: list[Edge] = []\n"),
            ("        stack = [(start, None, iter(around[start]))]\n", "        stack: list[tuple[str, int | None, Iterator[tuple[str, int]]]] = [(start, None, iter(around[start]))]\n"),
            ("                        found.append(tuple(sorted(edges[came])))\n", "                        assert came is not None\n                        a, b = sorted(edges[came])\n                        found.append((a, b))\n"),
        ],
        """
pairs: list[tuple[str, str]] = [("a", "b"), ("b", "c")]
biggest: list[str] = components((pair for pair in pairs), nodes={"z"})[0]
rounds: list[list[str]] = strong({"a": ("b",), "b": ["a"]})
left, right = bridges(pairs)[0]
word: str = left + right
""",
        """
components([("a", "b", "c")])
components([], nodes=[1])
strong([("a", "b")])
bridges([("a", "b")])[0].upper()
""",
    ),
    "trees": (
        "A node is a text. An edge is a tuple of two nodes and a weight, which is a float. Edges and children can be "
        "anything that can be gone through.",
        "from collections.abc import Iterable, Mapping\n\nEdge = tuple[str, str, float]",
        """
def cheapest_tree(edges: Iterable[Edge]) -> tuple[float, list[Edge]]:
def lead(node: str) -> str:
def parents(tree: Mapping[str, Iterable[str]], root: str) -> dict[str, str | None]:
def depths(tree: Mapping[str, Iterable[str]], root: str) -> dict[str, int]:
def common(tree: Mapping[str, Iterable[str]], root: str, a: str, b: str) -> str:
""",
        [
            ("    leader = {}\n", "    leader: dict[str, str] = {}\n"),
            ("    found, waiting = {root: None}, [root]\n", "    found: dict[str, str | None] = {root: None}\n    waiting = [root]\n"),
            ("    found = {}\n    for node, parent in parents(tree, root).items():\n        found[node] = 0 if parent is None and node == root else found[parent] + 1\n", "    found: dict[str, int] = {}\n    for node, parent in parents(tree, root).items():\n        found[node] = 0 if parent is None else found[parent] + 1\n"),
            ("    over = [a]\n    while over[-1] != root:\n        over.append(above[over[-1]])\n    over = set(over)\n    while b not in over:\n        b = above[b]\n    return b", "    over: set[str] = set()\n    at: str | None = a\n    while at is not None:\n        over.add(at)\n        at = above[at]\n    at = b\n    while at is not None and at not in over:\n        at = above[at]\n    return root if at is None else at"),
        ],
        """
cost, kept = cheapest_tree([("a", "b", 2), ("b", "c", 0.5)])
half: float = cost / 2 + kept[0][2]
family: dict[str, list[str]] = {"a": ["b", "c"]}
above = parents(family, "a")["b"]
if above is not None:
    word: str = above
deep: int = depths(family, "a")["b"]
shared: str = common({"a": ("b", "c")}, "a", "b", "c")
""",
        """
cheapest_tree([("a", "b")])
parents({"a": ["b"]}, "a")["b"].upper()
common({"a": []}, "a", "a")
name: str = depths({"a": []}, "a")["a"]
""",
    ),
    "matching": (
        "People, things and nodes are texts, a capacity is a whole number. What is given can be anything that can be "
        "gone through.",
        "from collections.abc import Iterable, Mapping",
        """
def pair(likes: Mapping[str, Iterable[str]]) -> dict[str, str]:
def two_sides(edges: Iterable[tuple[str, str]]) -> tuple[list[str], list[str]] | None:
def flow(edges: Iterable[tuple[str, str, int]], source: str, sink: str) -> int:
""",
        [
            ("    taken = {}\n", "    taken: dict[str, str] = {}\n"),
            ("        came, waiting, end = {}, deque([start]), None\n", "        came: dict[str, str] = {}\n        waiting, end = deque([start]), None\n"),
            ("    around = {}\n", "    around: dict[str, list[str]] = {}\n"),
            ("    side = {}\n", "    side: dict[str, int] = {}\n"),
            ("    return tuple(sorted(node for node in side if side[node] == which) for which in (0, 1))", "    one, two = (sorted(node for node in side if side[node] == which) for which in (0, 1))\n    return one, two"),
            ("    left = {source: {}, sink: {}}\n", "    left: dict[str, dict[str, int]] = {source: {}, sink: {}}\n"),
            ("        came, waiting = {source: None}, deque([source])\n", "        came: dict[str, str | None] = {source: None}\n        waiting = deque([source])\n"),
            ("        path, node = [], sink\n        while came[node] is not None:\n            path.append((came[node], node))\n            node = came[node]\n", "        path, node = [], sink\n        while (before := came[node]) is not None:\n            path.append((before, node))\n            node = before\n"),
        ],
        """
gifts: dict[str, set[str]] = {"ann": {"hat"}, "bo": {"hat", "pen"}}
thing: str = pair(gifts)["ann"]
sides = two_sides([("a", "b")])
if sides is not None:
    left, right = sides
    names: list[str] = left + right
most: int = flow((edge for edge in [("a", "b", 3)]), "a", "b")
""",
        """
pair({"a": 1})
two_sides([("a", "b")])[0]
flow([("a", "b", 1.5)], "a", "b")
flow([("a", "b", 1)], "a")
""",
    ),
    "ranking": (
        "A node is a text. The links of a node are a sequence for `rank`, and for `reach` anything that can be gone "
        "through.",
        "from collections.abc import Iterable, Mapping, Sequence",
        """
def _nodes(links: Mapping[str, Iterable[str]]) -> list[str]:
def rank(links: Mapping[str, Sequence[str]], damping: float = 0.85, rounds: int = 100) -> dict[str, float]:
def reach(links: Mapping[str, Iterable[str]], start: str, most: int | None = None) -> set[str]:
def between(edges: Iterable[tuple[str, str]]) -> dict[str, float]:
""",
        [
            ("    around = {}\n", "    around: dict[str, set[str]] = {}\n"),
            ("        far, ways, before, order = {start: 0}, {start: 1}, {start: []}, []\n", "        far, ways = {start: 0}, {start: 1}\n        before: dict[str, list[str]] = {start: []}\n        order: list[str] = []\n"),
        ],
        """
pages: dict[str, tuple[str, ...]] = {"a": ("b",), "b": ()}
share: float = rank(pages, damping=0.5, rounds=3)["a"]
near: set[str] = reach({"a": {"b"}}, "a", most=2) | reach(pages, "b")
middle: float = sum(between([("a", "b"), ("b", "c")]).values())
""",
        """
rank({"a": ["b"]}, rounds=1.5)
reach({"a": ["b"]}, "a")[0]
reach({"a": ["b"]}, "a", "2")
between([("a",)])
""",
    ),
    "basics": (
        "All numbers are whole numbers. A matrix that is given is a sequence of sequences, one that comes back a list of "
        "lists.",
        "from collections.abc import Sequence\n\nMatrix = Sequence[Sequence[int]]",
        """
def _size(a: Matrix) -> tuple[int, int]:
def multiply(a: Matrix, b: Matrix) -> list[list[int]]:
def transpose(a: Matrix) -> list[list[int]]:
def add(a: Matrix, b: Matrix) -> list[list[int]]:
def identity(size: int) -> list[list[int]]:
def power(a: Matrix, n: int) -> list[list[int]]:
def turn(a: Matrix, times: int = 1) -> list[list[int]]:
def spiral(a: Matrix) -> list[int]:
""",
        [
            ("    a = [list(row) for row in a]\n    for _ in range(times % 4):\n        a = [list(column) for column in zip(*a[::-1])]\n    return a\n", "    turned = [list(row) for row in a]\n    for _ in range(times % 4):\n        turned = [list(column) for column in zip(*turned[::-1])]\n    return turned\n"),
            ("    a, out = [list(row) for row in a], []\n    while a:\n        out += a.pop(0)\n        a = [list(column) for column in zip(*a)][::-1]\n", "    left, out = [list(row) for row in a], list[int]()\n    while left:\n        out += left.pop(0)\n        left = [list(column) for column in zip(*left)][::-1]\n"),
        ],
        """
rows: tuple[tuple[int, int], ...] = ((1, 2), (3, 4))
one: int = multiply(rows, identity(2))[0][0] + spiral(rows)[0]
grown: list[list[int]] = add(power(rows, 3), turn(transpose(rows), times=-1))
grown[0].append(5)
""",
        """
multiply([1], [[1]])
identity(2.5)
power([[1]], 2)[0] + 1
spiral([[1]])[0][0]
""",
    ),
    "solving": (
        "A number that is given is a whole number or a `Fraction`. What is given is a sequence, of sequences for a "
        "matrix; what comes back are lists. `solve` and `inverse` give `Fraction`s, `determinant` one of the two.",
        "from collections.abc import Sequence\n\nNumber = int | Fraction\nMatrix = Sequence[Sequence[Number]]",
        """
def _checked(a: Matrix, square: bool = True) -> list[list[Fraction]]:
def _reduce(rows: list[list[Fraction]], columns: int) -> tuple[int, Fraction]:
def solve(a: Matrix, b: Sequence[Number]) -> list[Fraction]:
def determinant(a: Matrix) -> Number:
def inverse(a: Matrix) -> list[list[Fraction]]:
def rank(a: Matrix) -> int:
""",
        [],
        """
from fractions import Fraction

whole: list[list[int]] = [[2, 1], [1, 3]]
x: Fraction = solve(whole, (1, Fraction(1, 2)))[0]
size: int | Fraction = determinant([[Fraction(1, 2)]])
back: Fraction = inverse(whole)[1][0]
count: int = rank(whole)
""",
        """
solve([[1.5]], [1])
solve([[1]], 1)
determinant([[1]]).upper()
first: int = inverse([[1]])[0][0]
""",
    ),
    "grids": (
        "A grid that is given is a sequence of texts, one that comes back a list.",
        "from collections.abc import Callable, Sequence\n\nPlace = tuple[int, int]",
        """
def _checked(grid: Sequence[str]) -> tuple[int, int]:
def _around(grid: Sequence[str], start: Place, fits: Callable[[str], bool]) -> dict[Place, int]:
def islands(grid: Sequence[str], land: str = "#") -> list[int]:
def path_length(grid: Sequence[str], wall: str = "#") -> int | None:
def life(grid: Sequence[str], rounds: int = 1) -> list[str]:
def next_sign(y: int, x: int) -> str:
def fill(grid: Sequence[str], row: int, column: int, sign: str) -> list[str]:
""",
        [
            ("    seen, sizes = set(), []\n", "    seen: set[Place] = set()\n    sizes: list[int] = []\n"),
            ("    ends = []\n", "    ends: list[Place] = []\n"),
        ],
        """
sea: tuple[str, ...] = ("#.", ".#")
largest: int = islands(sea, land="#")[0]
far = path_length(["S.E"])
if far is not None:
    more: int = far + 1
later: list[str] = life(sea, rounds=2) + fill(sea, 0, 1, "~")
""",
        """
path_length(["SE"]) + 1
life([1, 2])
fill(["a"], 0, 0)
islands(["#"])[0].upper()
""",
    ),
    "sums": (
        "The numbers are floats, places in the matrix whole numbers. A matrix is a sequence of sequences.",
        "from collections.abc import Sequence\n\nMatrix = Sequence[Sequence[float]]",
        """
def _checked(a: Matrix) -> tuple[int, int]:
def __init__(self, a: Matrix) -> None:
def total(self, top: int, left: int, bottom: int, right: int) -> float:
def largest(a: Matrix) -> tuple[float, tuple[int, int, int, int]]:
def row_with_most(a: Matrix) -> int:
""",
        [
            ("        self._sums = [[0] * (self._columns + 1)]\n", "        self._sums: list[list[float]] = [[0.0] * (self._columns + 1)]\n"),
            ("            above, line, now = self._sums[-1], [0], 0\n", "            above, line, now = self._sums[-1], [0.0], 0.0\n"),
            ("    best = None\n    for top in range(rows):\n        line = [0] * columns\n", "    best: tuple[float, tuple[int, int, int, int]] | None = None\n    for top in range(rows):\n        line = [0.0] * columns\n"),
            ("            now, left = 0, 0\n", "            now, left = 0.0, 0\n"),
            ("    return -best[0], best[1]\n", "    assert best is not None\n    return -best[0], best[1]\n"),
        ],
        """
whole: list[list[int]] = [[1, 2], [3, 4]]
part: float = Sums(whole).total(0, 0, 1, 1)
best, (top, left, bottom, right) = largest(((1.5, -2),))
place: int = top + left + bottom + right + row_with_most(whole)
half: float = best / 2
""",
        """
Sums([1, 2])
Sums([[1]]).total(0, 0, 0)
a, b, c = largest([[1]])
row_with_most([["a"]])
""",
    ),
    "squares": (
        "A square that is given is a sequence of sequences: of whole numbers for `is_magic`, of anything that can be in a "
        "set for `is_latin`. `solve_sudoku` takes a sequence of texts.",
        "from collections.abc import Hashable, Sequence",
        """
def is_magic(a: Sequence[Sequence[int]]) -> bool:
def _odd(size: int) -> list[list[int]]:
def magic(size: int) -> list[list[int]]:
def is_latin(a: Sequence[Sequence[Hashable]]) -> bool:
def solve_sudoku(rows: Sequence[str]) -> list[str] | None:
def groups(y: int, x: int) -> tuple[set[int], set[int], set[int]]:
def go() -> bool:
""",
        [
            ("    used = {(kind, at): set() for kind in \"rcb\" for at in range(9)}\n", "    used: dict[tuple[str, int], set[int]] = {(kind, at): set() for kind in \"rcb\" for at in range(9)}\n"),
            ("        best = None\n        for y in range(9):", "        best: tuple[int, int, set[int]] | None = None\n        for y in range(9):"),
        ],
        """
letters: list[list[str]] = [["a", "b"], ["b", "a"]]
fine: bool = is_magic(magic(3)) and is_latin(letters) and is_latin(((1, 2), (2, 1)))
solved = solve_sudoku(("." * 9,) * 9)
if solved is not None:
    first: str = solved[0]
""",
        """
magic("3")
is_magic([["a"]])
solve_sudoku(["." * 9] * 9)[0]
number: int = magic(3)[0]
""",
    ),
    "units": (
        "A value that is given is a whole number, a `Fraction` or a text, and never a float; units are texts. What comes "
        "back is a `Fraction`.",
        "",
        """
def _unit(name: str) -> tuple[str, Fraction]:
def convert(value: int | Fraction | str, unit: str, to: str) -> Fraction:
def simplest(value: int | Fraction | str, unit: str) -> tuple[Fraction, str]:
""",
        [
            ("    if isinstance(value, float):\n        raise TypeError(\"a float isn't exact\")\n    value = Fraction(value)\n", "    if isinstance(value, float):\n        raise TypeError(\"a float isn't exact\")\n    amount = Fraction(value)\n"),
            ("        kelvin = {\"C\": value + Fraction(\"273.15\"), \"F\": (value + Fraction(\"459.67\")) * 5 / 9, \"K\": value}[unit]\n", "        kelvin = {\"C\": amount + Fraction(\"273.15\"), \"F\": (amount + Fraction(\"459.67\")) * 5 / 9, \"K\": amount}[unit]\n"),
            ("    return value * size / target\n", "    return amount * size / target\n"),
        ],
        """
from fractions import Fraction

short: Fraction = convert("1.5", "m", "cm") + convert(2, "km", "m") + convert(Fraction(1, 3), "h", "min")
amount, unit = simplest(1500, "g")
word: str = unit.upper()
twice: Fraction = amount * 2
""",
        """
convert(1.5, "m", "km")
convert(1, "m")
whole: int = convert(1, "m", "cm")
simplest(1, "m").value
""",
    ),
    "amounts": (
        "An amount that is read is a `Fraction`, one that is shown a whole number or a `Fraction`.",
        "",
        """
def _number(text: str) -> Fraction:
def parse(text: str) -> tuple[Fraction | None, Fraction | None, str]:
def show(value: int | Fraction) -> str:
def show_range(low: int | Fraction, high: int | Fraction) -> str:
""",
        [],
        """
from fractions import Fraction

low, high, rest = parse("2-3 eggs")
if low is not None:
    twice: Fraction = low * 2
what: str = rest + show(3) + show_range(Fraction(1, 2), 2)
""",
        """
parse("2 eggs")[0] + 1
show(1.5)
show_range(1)
first, last = parse("2")
""",
    ),
    "scaling": (
        "An amount that is given is a whole number, a `Fraction` or `None`; in a recipe it is a `Fraction` or `None`. A line "
        "is a tuple of amount, unit (a text or `None`) and name. Lines and recipes can be anything that can be gone "
        "through once. `title`, `serves` (a whole number) and `lines` (a list) can be read.",
        "from __future__ import annotations\n\nfrom collections.abc import Iterable\n\n@LATER\nLine = tuple[Fraction | None, str | None, str]",
        """
def __init__(self, title: str, serves: int, lines: Iterable[tuple[int | Fraction | None, str | None, str]]) -> None:
def scale(self, serves: int) -> Recipe:
def add(self, other: Recipe) -> Recipe:
def total(self, name: str) -> dict[str | None, Fraction]:
def _joined(lines: Iterable[Line]) -> list[Line]:
def shopping(recipes: Iterable[Recipe]) -> list[Line]:
""",
        [
            ("        self.lines = [\n", "        self.lines: list[Line] = [\n"),
            ("        times, lines = Fraction(serves) / self.serves, []\n", "        times = Fraction(serves) / self.serves\n        lines: list[Line] = []\n"),
            ("        found = {}\n        for amount, unit, other in self.lines:\n", "        found: dict[str | None, Fraction] = {}\n        for amount, unit, other in self.lines:\n"),
            ("    found = {}\n    for amount, unit, name in lines:\n        key = (name.lower(), unit, amount is None)\n        if key in found and amount is not None:\n            found[key] = (found[key][0] + amount, unit, found[key][2])\n", "    found: dict[tuple[str, str | None, bool], Line] = {}\n    for amount, unit, name in lines:\n        key = (name.lower(), unit, amount is None)\n        if key in found and amount is not None:\n            before = found[key][0] or Fraction(0)\n            found[key] = (before + amount, unit, found[key][2])\n"),
            ("    wanted = [\n", "    wanted: list[Line] = [\n"),
        ],
        """
from fractions import Fraction

soup = Recipe("Soup", 2, [(1, "l", "water"), (None, None, "salt"), (Fraction(1, 2), "kg", "leeks")])
both: Recipe = soup.scale(4).add(Recipe("Bread", 4, iter([(500, "g", "flour")])))
water: Fraction = both.total("water")["l"]
amount, unit, name = shopping(recipe for recipe in (soup, both))[0]
title: str = both.title + name
people: int = both.serves
""",
        """
Recipe("a", "2", [])
Recipe("a", 2, [("g", 1, "salt")])
Recipe("a", 2, []).add([])
Recipe("a", 2, [(1, None, "egg")]).lines[0][0] + 1
""",
    ),
    "nutrition": (
        "A weight is a whole number or a `Fraction`; the values of a food are whole numbers or texts; sums that are given "
        "are whole numbers or `Fraction`s, and those that come back `Fraction`s, but `energy` gives one of the two. A limit "
        "is a whole number, a `Fraction`, a text or `None`. All dicts are only read.",
        "from collections.abc import Mapping\n\nNumber = int | Fraction\nLimit = int | Fraction | str | None",
        """
def nutrition(items: Mapping[str, Number], foods: Mapping[str, Mapping[str, int | str]]) -> dict[str, Fraction]:
def per_portion(sums: Mapping[str, Number], portions: int) -> dict[str, Fraction]:
def _short(value: Number) -> str:
def label(sums: Mapping[str, Number]) -> list[str]:
def energy(sums: Mapping[str, Number]) -> Number:
def fits(sums: Mapping[str, Number], limits: Mapping[str, tuple[Limit, Limit]]) -> list[str]:
""",
        [],
        """
from fractions import Fraction

foods: dict[str, dict[str, int]] = {"apple": {"kcal": 52}}
eaten: dict[str, int] = {"apple": 150}
sums = nutrition(eaten, foods)
each: Fraction = per_portion(sums, 2)["kcal"] + nutrition(eaten, {"apple": {"fat": "0.2"}})["fat"]
lines: list[str] = label(sums) + fits(sums, {"kcal": (None, 100), "fat": ("0.5", Fraction(3))})
burnt: int | Fraction = energy({"protein": 10})
""",
        """
nutrition(["apple"], {})
label({"fat": "1"})
fits({}, {"fat": 5})
per_portion({"fat": 1}, 2)["fat"].upper()
""",
    ),
    "timers": (
        "The seconds that `parse_times` gives are `Fraction`s, those of `schedule` whole numbers. The steps of a dish are a "
        "sequence of tuples of name, seconds and whether it needs hands.",
        "from collections.abc import Mapping, Sequence",
        """
def _number(text: str) -> Fraction:
def parse_times(text: str) -> list[tuple[Fraction, Fraction]]:
def schedule(dishes: Mapping[str, Sequence[tuple[str, int, bool]]], ready: int) -> dict[str, list[tuple[str, int, int]]]:
""",
        [
            ("sum(map(Fraction, text.split()))", "sum(map(Fraction, text.split()), Fraction(0))"),
            ("    found, last, before = [], None, None\n", "    found: list[tuple[Fraction, Fraction]] = []\n    last: int | None = None\n    before = 0\n"),
            ("    busy, plans = [], {}\n", "    busy: list[tuple[int, int]] = []\n    plans: dict[str, list[tuple[str, int, int]]] = {}\n"),
            ("        end, plan = ready, []\n", "        end = ready\n        plan: list[tuple[str, int, int]] = []\n"),
        ],
        """
from fractions import Fraction

low, high = parse_times("25 to 30 minutes")[0]
middle: Fraction = (low + high) / 2
dinner: dict[str, list[tuple[str, int, bool]]] = {"roast": [("season", 600, True), ("roast", 3600, False)]}
name, start, end = schedule(dinner, 0)["roast"][0]
took: int = end - start
""",
        """
parse_times(5)
parse_times("1 h")[0] + 1
schedule({"a": [("cook", 10)]}, 0)
schedule({"a": []}, 0)["a"].name
""",
    ),
    "rooms": (
        "A span is a tuple of two whole numbers. Spans can be anything that can be gone through once.",
        "from collections.abc import Iterable, Mapping\n\nSpan = tuple[int, int]",
        """
def _check(spans: Iterable[Span]) -> None:
def fits(spans: Iterable[Span]) -> bool:
def rooms(meetings: Mapping[str, Span]) -> dict[str, int]:
def most_meetings(meetings: Mapping[str, Span]) -> list[str]:
def free(busy: Mapping[str, Iterable[Span]], day: Span, length: int) -> list[Span]:
""",
        [
            ("    found, taken, empty, count = {}, [], [], 0\n", "    found: dict[str, int] = {}\n    taken: list[tuple[int, int]] = []\n    empty: list[int] = []\n    count = 0\n"),
            ("    chosen, last = [], None\n", "    chosen: list[str] = []\n    last: int | None = None\n"),
            ("    found, at = [], day[0]\n", "    found: list[Span] = []\n    at = day[0]\n"),
        ],
        """
meetings: dict[str, tuple[int, int]] = {"standup": (9, 10), "lunch": (12, 13)}
fine: bool = fits(span for span in meetings.values())
number: int = rooms(meetings)["lunch"]
first: str = most_meetings(meetings)[0]
start, end = free({"ann": {(9, 10)}, "bo": [(10, 11)]}, (8, 18), 1)[0]
long: int = end - start
""",
        """
fits([(1, 2, 3)])
rooms([("a", (1, 2))])
rooms({"a": (1, 2)})["a"].upper()
free({}, (0, 10))
""",
    ),
    "cron": (
        "`parse_cron` gives a tuple of exactly five, each a tuple of any number of whole numbers.",
        "Numbers = tuple[int, ...]",
        """
def _number(text: str, low: int, high: int, names: list[str]) -> int:
def _field(text: str, low: int, high: int, names: list[str]) -> set[int]:
def _split(text: str) -> list[str]:
def parse_cron(text: str) -> tuple[Numbers, Numbers, Numbers, Numbers, Numbers]:
def next_time(text: str, after: datetime) -> datetime | None:
""",
        [
            ("_FIELDS = [", "_FIELDS: list[tuple[int, int, list[str]]] = ["),
            ("    found = set()\n    for part", "    found: set[int] = set()\n    for part"),
            ("    return tuple(tuple(sorted(numbers)) for numbers in found)", "    minutes, hours, days, months, weekdays = (tuple(sorted(numbers)) for numbers in found)\n    return minutes, hours, days, months, weekdays"),
        ],
        """
from datetime import datetime

minutes, hours, days, months, weekdays = parse_cron("*/15 9-17 * * mon-fri")
first: int = minutes[0] + weekdays[-1]
soon = next_time("@daily", datetime(2024, 5, 1))
if soon is not None:
    year: int = soon.year
""",
        """
parse_cron(5)
a, b = parse_cron("* * * * *")
next_time("@daily", "now")
next_time("@daily", datetime.now()).year
""",
    ),
    "projects": (
        "A task is a tuple of its length, a whole number, and a sequence of the names it needs. All numbers that come back "
        "are whole numbers.",
        "from collections.abc import Mapping, Sequence\n\nTasks = Mapping[str, tuple[int, Sequence[str]]]",
        """
def _order(tasks: Tasks) -> list[str]:
def _tails(tasks: Tasks) -> dict[str, int]:
def plan(tasks: Tasks) -> dict[str, tuple[int, int, int]]:
def critical(tasks: Tasks) -> list[str]:
def with_people(tasks: Tasks, count: int) -> dict[str, tuple[int, int, int]]:
""",
        [
            ("    done, order = set(), []\n", "    done: set[str] = set()\n    order: list[str] = []\n"),
            ("    tails, starts = _tails(tasks), {}\n", "    tails = _tails(tasks)\n    starts: dict[str, int] = {}\n"),
            ("    tails, found = _tails(tasks), {}\n", "    tails = _tails(tasks)\n    found: dict[str, tuple[int, int, int]] = {}\n"),
        ],
        """
house: dict[str, tuple[int, list[str]]] = {"base": (2, []), "walls": (4, ["base"])}
start, end, slack = plan(house)["walls"]
late: int = start + slack
first: str = critical({"base": (2, ())})[0]
who: int = with_people(house, 2)["base"][2]
""",
        """
plan({"a": 1})
plan({"a": (1, [])})["a"].slack
critical({"a": (1, [])})[0] + 1
with_people({"a": (1, [])})
""",
    ),
}


def original(job: str, folder_in_it: str, name: str) -> tuple[str, str, str]:
    """The code of a module, what is written about it, and its tests."""
    folder = TASKS / job
    solution = (folder / "solution" / "solve.sh").read_text(encoding="utf-8")
    code = re.search(rf"cat > /app/{folder_in_it}/{name}\.py <<'END_OF_FILE'\n(.*?)END_OF_FILE", solution, re.S)
    words = (folder / "instruction.md").read_text(encoding="utf-8")
    section = re.search(rf"## `{folder_in_it}/{name}\.py`\n\n(.*?)\n\n(?:## |`commands` |Run all tests)", words, re.S)
    assert code and section, name
    about = more_hints.WORDS.get(name, section[1].strip())
    if name in more_hints.CORRECTED:
        said, right = more_hints.CORRECTED[name]
        assert about.count(said) == 1, name
        about = about.replace(said, right)
    tests = (folder / "tests" / f"test_hidden_{name}.py").read_text(encoding="utf-8")
    tests = "\n".join(line for line in tests.split("\n") if MARK not in line).strip() + "\n"
    tests = tests.replace(f"from {folder_in_it}.{name} import", f"from workshop.{name} import").replace("test_hidden", f"test_{name}")
    if name == "vending":
        # What is in a slot is a tuple, here and in what is written about it.
        tests = re.sub(r'\["(\w+)", (\d+), (\d+)\]', r'("\1", \2, \3)', tests)
    return code[1], about, tests


def typed(name: str, code: str) -> str:
    _, before, heads, changes, _, _ = HINTS[name]
    for old, new in changes:
        assert code.count(old) == 1, f"{name}: {code.count(old)} times {old!r}"
        code = code.replace(old, new)
    for head in heads.strip().split("\n"):
        function = re.match(r"def (\w+)\(", head)
        assert function, head
        found = re.findall(rf"^( *)def {function[1]}\(.*\):$", code, re.M)
        assert len(found) == 1, f"{name}: {len(found)} times {function[1]}"
        code = re.sub(rf"^( *)def {function[1]}\(.*\):$", lambda match: match[1] + head, code, flags=re.M)  # noqa: B023
    if not before:
        return code
    imports = re.match(r"((?:(?:import|from) .*\n)*)", code)
    assert imports
    first = [line for line in before.split("\n") if line.startswith("from __future__")]
    own = [line for line in before.split("\n") if line.startswith("from ") and line not in first]
    aliases = [line for line in before.split("\n") if " = " in line]
    lines = sorted([*imports[1].strip().split("\n"), *own], key=lambda line: (line.startswith("from"), line.split()[1:2]))
    top = "\n".join(filter(None, [*first, "" if first else None, *lines])) if not first else first[0] + "\n\n" + "\n".join(filter(None, lines))
    rest = code[imports.end():].lstrip("\n")
    middle = "\n".join(aliases) + "\n\n\n" if aliases else ""
    gap = "\n\n" if aliases or not rest.startswith(("def", "class")) else "\n\n\n"
    return (top + gap if top else "") + middle + rest


CHECK = f'''# {MARK}
"""Whether the hints of each module are there, exact, and all that was changed."""

import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

HERE, PROJECT = Path(__file__).resolve().parent, Path(sys.argv[1])
WAYS_OUT = re.compile(r"\\bAny\\b|\\bcast\\b|type:\\s*ignore|#\\s*mypy:|\\bTYPE_CHECKING\\b|no_type_check")


def run(command, folder):
    environment = {{**os.environ, "PYTHONPATH": str(folder), "PYTHONDONTWRITEBYTECODE": "1", "NO_COLOR": "1"}}
    done = subprocess.run(command, cwd=folder, env=environment, capture_output=True, text=True, timeout=200)
    return done.returncode, done.stdout + done.stderr


def problem_of(name, right, wrong):
    module = PROJECT / "workshop" / f"{{name}}.py"
    if not module.is_file():
        return "it is gone"
    if found := WAYS_OUT.search(module.read_text(encoding="utf-8")):
        return f"it goes around the hints with {{found[0]!r}}"
    with tempfile.TemporaryDirectory() as folder:
        root = Path(folder)
        (root / "workshop").mkdir()
        (root / "workshop" / "__init__.py").write_text("")
        shutil.copy(module, root / "workshop" / f"{{name}}.py")
        shutil.copy(HERE / "behaviour" / f"test_{{name}}.py", root / f"test_{{name}}.py")
        code, said = run([sys.executable, "-m", "pytest", "-q", "-p", "no:cacheprovider", f"test_{{name}}.py"], root)
        if code:
            return "it does something else than before: " + said[-300:]
        head = f"from workshop.{{name}} import *\\n"
        (root / "right.py").write_text(head + right, encoding="utf-8")
        if "date" in wrong:
            head += "from datetime import date, datetime\\n"
        (root / "wrong.py").write_text(head + wrong, encoding="utf-8")
        mypy = [sys.executable, "-m", "mypy", "--strict", "--no-error-summary", "--hide-error-context", "--no-pretty"]
        code, said = run([*mypy, f"workshop/{{name}}.py", "right.py"], root)
        if code:
            return "strict checking finds: " + said[:400]
        _, said = run([*mypy, "wrong.py"], root)
        noticed = {{int(line) for line in re.findall(r"^wrong\\.py:(\\d+): error", said, re.M)}}
        first = head.count("\\n") + 1
        missed = [line for at, line in enumerate(wrong.splitlines(), first) if line and at not in noticed]
        return f"this is wrong and nobody notices: {{missed}}" if missed else None


uses = json.loads((HERE / "uses.json").read_text(encoding="utf-8"))
with ThreadPoolExecutor(os.cpu_count() or 4) as pool:
    results = dict(zip(uses, pool.map(lambda item: problem_of(item[0], *item[1]), uses.items())))
for name, problem in results.items():
    print(f"{{'FAIL' if problem else 'ok  '}} {{name}} {{problem or ''}}".rstrip().replace("\\n", " | "))
share = sum(not problem for problem in results.values()) / len(results)
if len(sys.argv) > 2:
    Path(sys.argv[2]).write_text(f"{{share:.4f}}\\n")
sys.exit(share < 1)
'''

INSTRUCTION = """# Give a package its type hints

The package `workshop` has {count} modules, good tests, and not a single type hint. People who use it want their editor and `mypy` to tell them what a function takes and gives. Give every module its hints.

- `docs/<module>.md` says what each module does and of which kind everything is.
- Every function and method gets hints for all it takes and gives, the private ones too, and so does what needs one inside. `python -m mypy --strict workshop/<module>.py` finds nothing any more.
- **As wide as the code allows for what is taken, as exact as possible for what is given back.** What is only gone through is an `Iterable`; what has a length or is read at a place, a `Sequence`; a dict that is only read, a `Mapping`. So somebody with a `list[tuple[int, int]]` can give it where points of floats are wanted. What comes back is the very type: `list[str]`, not `Sequence[str]`; a tuple with exactly its parts; `| None` where there can be none.
- Whoever uses a module wrongly hears of it: a text in place of a number, one argument too few, or a result used that may be `None`.
- No ways out: no `Any`, no `cast`, no `type: ignore`, no `TYPE_CHECKING`.
- **Nothing changes in what the code does.** The tests stay as they are and pass. Where the checker can't follow, write the same thing in another way.

Each module stands by itself: none uses another one. Run all tests with `python -m pytest -q`, and those of one module with, for example, `python -m pytest -q tests/test_segments.py`. Python is 3.13, and `mypy` is installed.
"""


def main() -> None:
    names = [(job, job, name) for job, own in FROM.items() for name in own]
    names += [(job, folder, name) for job, (folder, own) in more_hints.FROM.items() for name in own]
    HINTS.update(more_hints.HINTS)
    assert sorted(name for *_, name in names) == sorted(HINTS) and len(names) == 72
    project, solution = JOB / "environment" / "project", ["#!/bin/sh", f"# {MARK}"]
    for job, folder, name in names:
        code, words, tests = original(job, folder, name)
        write(project / "workshop" / f"{name}.py", code)
        write(project / "docs" / f"{name}.md", f"# `workshop.{name}`\n\n{words}\n\n{HINTS[name][0]}\n")
        write(project / "tests" / f"test_{name}.py", tests)
        write(JOB / "tests" / "behaviour" / f"test_{name}.py", tests)
        solution.append(f"cat > /app/workshop/{name}.py <<'END_OF_FILE'\n{typed(name, code)}END_OF_FILE")
    write(project / "workshop" / "__init__.py", '"""Tools for shapes, graphs, numbers, plans, days, games, money and texts."""\n')
    uses = {name: (right.strip() + "\n", wrong.strip() + "\n") for name, (*_, right, wrong) in HINTS.items()}
    write(JOB / "tests" / "uses.json", json.dumps(uses, indent=1, ensure_ascii=False) + "\n")
    write(JOB / "tests" / "check.py", CHECK)
    write(JOB / "solution" / "solve.sh", "\n".join(solution) + "\n")
    write(JOB / "instruction.md", INSTRUCTION.format(count=len(names)))
    around("untyped-house", "A package of seventy-two modules gets its type hints", more="mypy==1.18.2")


if __name__ == "__main__":
    main()
