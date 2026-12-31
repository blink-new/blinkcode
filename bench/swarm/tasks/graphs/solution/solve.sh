#!/bin/sh
# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
cat > /app/graphs/order.py <<'END_OF_FILE'
import heapq


class CircleError(ValueError):
    def __init__(self, circle):
        super().__init__("circle: " + " -> ".join(map(str, circle)))
        self.circle = circle


def _read(needs):
    waits = {task: set(first) for task, first in needs.items()}
    for first in list(waits.values()):
        for task in first:
            waits.setdefault(task, set())
    opens = {task: [] for task in waits}
    for task, first in waits.items():
        for other in first:
            opens[other].append(task)
    return waits, opens


def _circle(waits):
    node, path = min(waits), []
    seen = {}
    while node not in seen:
        seen[node] = len(path)
        path.append(node)
        node = min(waits[node])
    circle = path[seen[node]:]
    at = circle.index(min(circle))
    return circle[at:] + circle[:at]


def order(needs):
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


def stages(needs):
    order(needs)
    waits, opens = _read(needs)
    now, found = sorted(task for task, first in waits.items() if not first), []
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
cat > /app/graphs/paths.py <<'END_OF_FILE'
import heapq


def _check(graph, *nodes):
    known = set(graph)
    for around in graph.values():
        known.update(around)
        if any(weight < 0 for weight in around.values()):
            raise ValueError("a weight is negative")
    for node in nodes:
        if node not in known:
            raise KeyError(node)


def _from(graph, start):
    best, waiting = {}, [(0, 0, start)]
    while waiting:
        far, count, node = heapq.heappop(waiting)
        if node in best:
            continue
        best[node] = (far, count)
        for other, weight in graph.get(node, {}).items():
            if other not in best:
                heapq.heappush(waiting, (far + weight, count + 1, other))
    return best


def shortest(graph, start, end):
    _check(graph, start, end)
    turned = {}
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


def distances(graph, start):
    _check(graph, start)
    return {node: far for node, (far, _) in _from(graph, start).items()}


def steps(graph, start):
    _check(graph, start)
    return distances({node: dict.fromkeys(around, 1) for node, around in graph.items()}, start)
END_OF_FILE
cat > /app/graphs/groups.py <<'END_OF_FILE'
def _sorted(groups):
    return sorted((sorted(group) for group in groups), key=lambda group: (-len(group), group[0]))


def _around(edges, nodes=()):
    around = {node: [] for node in nodes}
    for index, (a, b) in enumerate(edges):
        around.setdefault(a, []).append((b, index))
        around.setdefault(b, []).append((a, index))
    return around


def components(edges, nodes=()):
    around, seen, groups = _around(edges, nodes), set(), []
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


def strong(graph):
    ahead = {node: list(around) for node, around in graph.items()}
    for around in list(ahead.values()):
        for node in around:
            ahead.setdefault(node, [])
    behind = {node: [] for node in ahead}
    for node, around in ahead.items():
        for other in around:
            behind[other].append(node)
    seen, ended = set(), []
    for start in ahead:
        if start in seen:
            continue
        seen.add(start)
        stack = [(start, iter(ahead[start]))]
        while stack:
            node, rest = stack[-1]
            other = next((other for other in rest if other not in seen), None)
            if other is None:
                ended.append(node)
                stack.pop()
            else:
                seen.add(other)
                stack.append((other, iter(ahead[other])))
    placed, groups = set(), []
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


def bridges(edges):
    edges = list(edges)
    around, when, low, found = _around(edges), {}, {}, []
    for start in around:
        if start in when:
            continue
        when[start] = low[start] = len(when)
        stack = [(start, None, iter(around[start]))]
        while stack:
            node, came, rest = stack[-1]
            step = next(rest, None)
            if step is None:
                stack.pop()
                if stack:
                    before = stack[-1][0]
                    low[before] = min(low[before], low[node])
                    if low[node] > when[before]:
                        found.append(tuple(sorted(edges[came])))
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
cat > /app/graphs/trees.py <<'END_OF_FILE'
def cheapest_tree(edges):
    leader = {}

    def lead(node):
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


def parents(tree, root):
    found, waiting = {root: None}, [root]
    for node in waiting:
        for child in tree.get(node, []):
            if child in found:
                raise ValueError(f"{child!r} is reached twice")
            found[child] = node
            waiting.append(child)
    return found


def depths(tree, root):
    found = {}
    for node, parent in parents(tree, root).items():
        found[node] = 0 if parent is None and node == root else found[parent] + 1
    return found


def common(tree, root, a, b):
    above = parents(tree, root)
    for node in (a, b):
        if node not in above:
            raise KeyError(node)
    over = [a]
    while over[-1] != root:
        over.append(above[over[-1]])
    over = set(over)
    while b not in over:
        b = above[b]
    return b
END_OF_FILE
cat > /app/graphs/matching.py <<'END_OF_FILE'
from collections import deque


def pair(likes):
    taken = {}
    for start in likes:
        # The shortest chain of people who would change their thing for another one.
        came, waiting, end = {}, deque([start]), None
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


def two_sides(edges):
    around = {}
    for a, b in edges:
        around.setdefault(a, []).append(b)
        around.setdefault(b, []).append(a)
    side = {}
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
    return tuple(sorted(node for node in side if side[node] == which) for which in (0, 1))


def flow(edges, source, sink):
    if source == sink:
        raise ValueError("source and sink are the same")
    left = {source: {}, sink: {}}
    for a, b, capacity in edges:
        left.setdefault(a, {})
        left.setdefault(b, {})
        left[a][b] = left[a].get(b, 0) + capacity
        left[b].setdefault(a, 0)
    total = 0
    while True:
        came, waiting = {source: None}, deque([source])
        while waiting and sink not in came:
            node = waiting.popleft()
            for other, room in left[node].items():
                if room > 0 and other not in came:
                    came[other] = node
                    waiting.append(other)
        if sink not in came:
            return total
        path, node = [], sink
        while came[node] is not None:
            path.append((came[node], node))
            node = came[node]
        most = min(left[a][b] for a, b in path)
        for a, b in path:
            left[a][b] -= most
            left[b][a] += most
        total += most
END_OF_FILE
cat > /app/graphs/ranking.py <<'END_OF_FILE'
from collections import deque


def _nodes(links):
    return list(dict.fromkeys([*links, *(node for around in links.values() for node in around)]))


def rank(links, damping=0.85, rounds=100):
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


def reach(links, start, most=None):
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


def between(edges):
    around = {}
    for a, b in edges:
        around.setdefault(a, set())
        around.setdefault(b, set())
        if a != b:
            around[a].add(b)
            around[b].add(a)
    result = dict.fromkeys(around, 0.0)
    for start in around:
        far, ways, before, order = {start: 0}, {start: 1}, {start: []}, []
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
