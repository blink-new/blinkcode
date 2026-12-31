import heapq


def _order(tasks):
    for name, (length, needs) in tasks.items():
        if length < 0 or any(need not in tasks for need in needs):
            raise ValueError(f"{name} can't be planned")
    done, order = set(), []
    while len(order) < len(tasks):
        ready = [name for name, (_, needs) in tasks.items() if name not in done and done.issuperset(needs)]
        if not ready:
            raise ValueError("the tasks need each other in a circle")
        order += ready
        done.update(ready)
    return order


def _tails(tasks):
    """The longest way from the start of each task to the end of the whole."""
    after = {name: 0 for name in tasks}
    for name in reversed(_order(tasks)):
        length, needs = tasks[name]
        after[name] += length
        for need in needs:
            after[need] = max(after[need], after[name])
    return after


def plan(tasks):
    tails, starts = _tails(tasks), {}
    for name in _order(tasks):
        starts[name] = max((starts[need] + tasks[need][0] for need in tasks[name][1]), default=0)
    whole = max((starts[name] + tasks[name][0] for name in tasks), default=0)
    return {
        name: (starts[name], starts[name] + tasks[name][0], whole - tails[name] - starts[name])
        for name in tasks
    }


def critical(tasks):
    found = plan(tasks)
    return sorted((name for name in found if found[name][2] == 0), key=lambda name: (found[name][0], name))


def with_people(tasks, count):
    if count < 1:
        raise ValueError("somebody has to do it")
    tails, found = _tails(tasks), {}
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
