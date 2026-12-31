#!/bin/sh
# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
cat > /app/station/frames.py <<'END_OF_FILE'
START = 0x7E


def build(payload):
    if len(payload) > 255:
        raise ValueError("too long")
    return bytes([START, len(payload), *payload, -(len(payload) + sum(payload)) % 256])


class Reader:
    def __init__(self):
        self._rest = b""

    def feed(self, data):
        rest, found = self._rest + bytes(data), []
        while True:
            at = rest.find(START)
            if at < 0:
                rest = b""
                break
            rest = rest[at:]
            if len(rest) < 2 or len(rest) < rest[1] + 3:
                break
            end = rest[1] + 3
            if sum(rest[1:end]) % 256 == 0:
                found.append(rest[2:end - 1])
                rest = rest[end:]
            else:
                rest = rest[1:]
        self._rest = rest
        return found
END_OF_FILE
cat > /app/station/values.py <<'END_OF_FILE'
SIZES = {1: 2, 2: 1, 3: 2, 4: 3}


def decode(payload):
    found, at = {}, 0
    while at < len(payload):
        kind = payload[at]
        if kind not in SIZES:
            raise ValueError(f"unknown kind {kind}")
        value = payload[at + 1:at + 1 + SIZES[kind]]
        if len(value) < SIZES[kind]:
            raise ValueError("the payload is cut off")
        at += 1 + SIZES[kind]
        if kind == 1:
            found["temperature"] = int.from_bytes(value, "big", signed=True) / 10
        elif kind == 2:
            if value[0] > 100:
                raise ValueError("more than all the water there can be")
            found["humidity"] = value[0]
        elif kind == 3:
            found["pressure"] = int.from_bytes(value, "big") / 10
        else:
            if value[2] >= 240:
                raise ValueError("no such direction")
            found["wind"] = int.from_bytes(value[:2], "big") / 100
            found["direction"] = value[2] * 1.5
    return found
END_OF_FILE
cat > /app/station/winds.py <<'END_OF_FILE'
from math import atan2, cos, degrees, hypot, radians, sin

NAMES = "N NNE NE ENE E ESE SE SSE S SSW SW WSW W WNW NW NNW".split()


def mean_direction(samples):
    samples = list(samples)
    east = sum(speed * sin(radians(angle)) for speed, angle in samples)
    north = sum(speed * cos(radians(angle)) for speed, angle in samples)
    whole = sum(speed for speed, _ in samples)
    if hypot(east, north) <= whole * 1e-6:
        return None
    return round(degrees(atan2(east, north)) % 360, 1) % 360


def name(angle):
    return NAMES[int((angle % 360 + 11.25) // 22.5) % 16]


def gust(samples):
    speeds = [speed for speed, _ in samples]
    if not speeds:
        return None
    size = min(3, len(speeds))
    return max(sum(speeds[at:at + size]) / size for at in range(len(speeds) - size + 1))
END_OF_FILE
cat > /app/station/smoothing.py <<'END_OF_FILE'
from statistics import mean
from statistics import median as middle


def median(values, width=3):
    if width < 1 or width % 2 == 0:
        raise ValueError("the width must be odd")
    half, found = width // 2, []
    for at, value in enumerate(values):
        near = [other for other in values[max(0, at - half):at + half + 1] if other is not None]
        found.append(None if value is None else middle(near))
    return found


def without_spikes(values, most):
    found = list(values)
    for at in range(1, len(values) - 1):
        before, value, after = values[at - 1:at + 2]
        if None in (before, value, after):
            continue
        if value - max(before, after) > most or min(before, after) - value > most:
            found[at] = (before + after) / 2
    return found


def every(values, count):
    if count < 1:
        raise ValueError("a group has at least one value")
    found = []
    for at in range(0, len(values), count):
        known = [value for value in values[at:at + count] if value is not None]
        found.append(mean(known) if known else None)
    return found
END_OF_FILE
cat > /app/station/alarms.py <<'END_OF_FILE'
class Alarm:
    def __init__(self, limit, margin, silence):
        self._limit, self._margin, self._silence = limit, margin, silence
        self._is_on = self._is_lost = False
        self._last = None

    def see(self, time, value):
        if value is None:
            if self._last is None:
                self._last = time
            if not self._is_lost and time - self._last >= self._silence:
                self._is_lost = True
                return "lost"
            return None
        was_lost, self._is_lost, self._last = self._is_lost, False, time
        if not self._is_on and value < self._limit:
            self._is_on = True
            return "on"
        if self._is_on and value >= self._limit + self._margin:
            self._is_on = False
            return "off"
        return "back" if was_lost else None
END_OF_FILE
cat > /app/station/storage.py <<'END_OF_FILE'
from bisect import bisect_left, insort
from datetime import UTC


class Storage:
    def __init__(self):
        self._days = {}

    @staticmethod
    def _utc(time):
        if time.tzinfo is None:
            raise ValueError("the time has no zone")
        return time.astimezone(UTC)

    def put(self, time, value):
        time = self._utc(time)
        times, values = self._days.setdefault(time.date(), ([], {}))
        if time not in values:
            insort(times, time)
        values[time] = value

    def between(self, start, end):
        start, end, found = self._utc(start), self._utc(end), []
        for day in self.days():
            if start.date() <= day <= end.date():
                times, values = self._days[day]
                some = times[bisect_left(times, start):bisect_left(times, end)]
                found += [(time, values[time]) for time in some]
        return found

    def days(self):
        return sorted(self._days)

    def extremes(self, day):
        if day not in self._days:
            return None
        values = self._days[day][1].values()
        return min(values), max(values)

    def forget_before(self, day):
        old = [known for known in self._days if known < day]
        return sum(len(self._days.pop(known)[0]) for known in old)
END_OF_FILE
cat > /app/station/reports.py <<'END_OF_FILE'
from decimal import ROUND_HALF_UP, Decimal


def _number(value):
    text = str(Decimal(str(value)).quantize(Decimal("0.1"), ROUND_HALF_UP))
    return "0.0" if text == "-0.0" else text


def _sign(before, now):
    if before is None or now is None:
        return ""
    change = Decimal(str(now)) - Decimal(str(before))
    return "^" if change >= Decimal("0.5") else "v" if change <= Decimal("-0.5") else "="


def table(rows):
    rows = sorted(rows, key=lambda row: (row[2] is None, row[2] or 0, row[0]))
    width = max((len(name) for name, _, _ in rows), default=0)
    return [
        f"{name:{width}}  {'-' if now is None else _number(now):>6} {_sign(before, now)}".rstrip()
        for name, before, now in rows
    ]


def summary(rows):
    known = [Decimal(str(now)) for _, _, now in rows if now is not None]
    mean = _number(sum(known) / len(known)) if known else "-"
    count = len(rows)
    return f"{count} station{'' if count == 1 else 's'}, mean {mean}, {count - len(known)} missing"
END_OF_FILE
