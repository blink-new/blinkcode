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
