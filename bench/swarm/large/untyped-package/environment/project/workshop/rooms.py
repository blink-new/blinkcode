import heapq


def _check(spans):
    if any(start >= end for start, end in spans):
        raise ValueError("a span must end after it starts")


def fits(spans):
    spans = sorted(spans)
    _check(spans)
    return all(one[1] <= two[0] for one, two in zip(spans, spans[1:]))


def rooms(meetings):
    _check(meetings.values())
    found, taken, empty, count = {}, [], [], 0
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


def most_meetings(meetings):
    _check(meetings.values())
    chosen, last = [], None
    for name, (start, end) in sorted(meetings.items(), key=lambda item: (item[1][1], item[0])):
        if last is None or start >= last:
            chosen.append(name)
            last = end
    return chosen


def free(busy, day, length):
    spans = sorted(span for own in busy.values() for span in own)
    _check([*spans, day])
    found, at = [], day[0]
    for start, end in [*spans, (day[1], day[1])]:
        start = min(start, day[1])
        if start - at >= length and start > at:
            found.append((at, start))
        at = max(at, end)
    return found
