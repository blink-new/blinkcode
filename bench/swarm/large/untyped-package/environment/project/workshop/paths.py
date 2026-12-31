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
