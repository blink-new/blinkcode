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
