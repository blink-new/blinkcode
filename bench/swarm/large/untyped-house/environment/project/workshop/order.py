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
