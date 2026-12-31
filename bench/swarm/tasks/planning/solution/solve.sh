#!/bin/sh
# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
cat > /app/planning/spans.py <<'END_OF_FILE'
def _checked(spans):
    spans = sorted((start, end) for start, end in spans)
    if any(start >= end for start, end in spans):
        raise ValueError("a span must end after it starts")
    return spans


def union(spans):
    joined = []
    for start, end in _checked(spans):
        if joined and start <= joined[-1][1]:
            joined[-1] = (joined[-1][0], max(end, joined[-1][1]))
        else:
            joined.append((start, end))
    return joined


def intersect(spans, others):
    one, two, found = union(spans), union(others), []
    i = j = 0
    while i < len(one) and j < len(two):
        start, end = max(one[i][0], two[j][0]), min(one[i][1], two[j][1])
        if start < end:
            found.append((start, end))
        if one[i][1] <= two[j][1]:
            i += 1
        else:
            j += 1
    return found


def subtract(spans, others):
    spans, others = union(spans), union(others)
    if not spans:
        return []
    low, high = spans[0][0], spans[-1][1]
    edges = [low, *(edge for span in others for edge in span), high]
    gaps = [(max(low, a), min(high, b)) for a, b in zip(edges[::2], edges[1::2])]
    return intersect(spans, [gap for gap in gaps if gap[0] < gap[1]])


def covered(spans):
    return sum(end - start for start, end in union(spans))


def busiest(spans):
    changes = {}
    for start, end in _checked(spans):
        changes[start] = changes.get(start, 0) + 1
        changes[end] = changes.get(end, 0) - 1
    times = [time for time in sorted(changes) if changes[time]]
    now, best = 0, (0, None, None)
    for time, after in zip(times, times[1:]):
        now += changes[time]
        if now > best[0]:
            best = (now, time, after)
    return best
END_OF_FILE
cat > /app/planning/rooms.py <<'END_OF_FILE'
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
END_OF_FILE
cat > /app/planning/cron.py <<'END_OF_FILE'
from datetime import datetime, timedelta

_MONTHS = "jan feb mar apr may jun jul aug sep oct nov dec".split()
_DAYS = "sun mon tue wed thu fri sat".split()
_SHORT = {
    "@hourly": "0 * * * *", "@daily": "0 0 * * *", "@weekly": "0 0 * * 0", "@monthly": "0 0 1 * *",
    "@yearly": "0 0 1 1 *",
}
_FIELDS = [(0, 59, []), (0, 23, []), (1, 31, []), (1, 12, _MONTHS), (0, 7, _DAYS)]


def _number(text, low, high, names):
    if text.lower() in names:
        return names.index(text.lower()) + low
    if not (text.isascii() and text.isdigit()) or not low <= int(text) <= high:
        raise ValueError(f"{text!r} doesn't fit")
    return int(text)


def _field(text, low, high, names):
    found = set()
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


def _split(text):
    fields = _SHORT.get(text.strip().lower(), text).split()
    if len(fields) != 5:
        raise ValueError("there must be five fields")
    return fields


def parse_cron(text):
    found = [_field(field, *about) for field, about in zip(_split(text), _FIELDS)]
    found[4] = {day % 7 for day in found[4]}
    return tuple(tuple(sorted(numbers)) for numbers in found)


def next_time(text, after):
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
cat > /app/planning/projects.py <<'END_OF_FILE'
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
END_OF_FILE
cat > /app/planning/limits.py <<'END_OF_FILE'
from collections import deque


class Bucket:
    def __init__(self, rate, size, clock):
        if rate <= 0 or size < 1:
            raise ValueError("rate and size must be above zero")
        self._rate, self._size, self._clock = rate, size, clock
        self._left, self._last = size, clock()

    def _fill(self):
        now = self._clock()
        self._left = min(self._size, self._left + max(0, now - self._last) * self._rate)
        self._last = max(now, self._last)

    def take(self, count=1):
        self._fill()
        if self._left + 1e-9 < count:
            return False
        self._left -= count
        return True

    def wait(self, count=1):
        self._fill()
        if count > self._size:
            return None
        return max(0, (count - self._left) / self._rate)


class Window:
    def __init__(self, limit, seconds, clock):
        self._limit, self._seconds, self._clock, self._calls = limit, seconds, clock, deque()

    def take(self):
        now = self._clock()
        while self._calls and self._calls[0] <= now - self._seconds:
            self._calls.popleft()
        if len(self._calls) >= self._limit:
            return False
        self._calls.append(now)
        return True


def backoff(attempt, base=1, most=60, random=None):
    if attempt < 1:
        raise ValueError("tries count from 1")
    wait = base
    for _ in range(attempt - 1):
        if wait >= most or wait == 0:
            break
        wait *= 2
    wait = min(wait, most)
    return wait * random() if random else wait
END_OF_FILE
