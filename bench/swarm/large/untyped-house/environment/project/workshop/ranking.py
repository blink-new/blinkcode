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
