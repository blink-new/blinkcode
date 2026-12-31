#!/bin/sh
# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
cat > /app/logtools/access.py <<'END_OF_FILE'
import re
from collections import Counter
from datetime import datetime

_TEXT = r'"((?:[^"\\]|\\.)*)"'
_LINE = re.compile(
    rf'(\S+) \S+ (\S+) \[([^\]]+)\] {_TEXT} (\d{{3}}) (\d+|-)(?: {_TEXT} {_TEXT})?'
)


def _plain(text):
    if text is None or text == "-":
        return None
    return re.sub(r'\\(["\\])', r"\1", text)


def parse_line(line):
    found = _LINE.fullmatch(line.rstrip("\r\n"))
    if not found:
        return None
    ip, user, time, request, status, size, referrer, agent = found.groups()
    words = _plain(request).split(" ") if request != "-" else []
    if len(words) != 3 or not words[2].startswith("HTTP/"):
        return None
    try:
        time = datetime.strptime(time, "%d/%b/%Y:%H:%M:%S %z")
    except ValueError:
        return None
    path, _, query = words[1].partition("?")
    return {
        "ip": ip, "user": None if user == "-" else user, "time": time, "method": words[0],
        "path": path, "query": query, "status": int(status), "size": 0 if size == "-" else int(size),
        "referrer": _plain(referrer), "agent": _plain(agent),
    }


def totals(lines):
    result = {"requests": 0, "bytes": 0, "errors": 0, "bad_lines": 0}
    paths = Counter()
    for line in lines:
        if not line.strip():
            continue
        entry = parse_line(line)
        if entry is None:
            result["bad_lines"] += 1
            continue
        result["requests"] += 1
        result["bytes"] += entry["size"]
        result["errors"] += entry["status"] >= 500
        paths[entry["path"]] += 1
    return {**result, "paths": sorted(paths.items(), key=lambda item: (-item[1], item[0]))}
END_OF_FILE
cat > /app/logtools/visits.py <<'END_OF_FILE'
def visits(events, gap=1800):
    by_user, found = {}, []
    for user, time, page in sorted(events, key=lambda event: event[1]):
        visit = by_user.get(user)
        if visit is None or time - visit["end"] > gap:
            visit = by_user[user] = {"user": user, "start": time, "end": time, "pages": []}
            found.append(visit)
        visit["end"] = time
        visit["pages"].append(page)
    return sorted(found, key=lambda visit: (visit["start"], visit["user"]))


def funnel(visits, steps):
    counts = [0] * len(steps)
    for visit in visits:
        at = 0
        for page in visit["pages"]:
            if at < len(steps) and page == steps[at]:
                counts[at] += 1
                at += 1
    return counts


def returning(visits):
    counts = {}
    for visit in visits:
        counts[visit["user"]] = counts.get(visit["user"], 0) + 1
    return sum(count > 1 for count in counts.values()) / len(counts) if counts else 0.0
END_OF_FILE
cat > /app/logtools/numbers.py <<'END_OF_FILE'
from bisect import bisect_right
from collections import deque
from fractions import Fraction
from math import ceil


def percentile(values, p):
    values = sorted(values)
    if not values or not 0 <= p <= 100:
        raise ValueError("no such percentile")
    return values[max(1, ceil(Fraction(p) * len(values) / 100)) - 1]


def histogram(values, edges):
    if not edges or any(a >= b for a, b in zip(edges, edges[1:])):
        raise ValueError("the edges must rise")
    counts = [0] * (len(edges) + 1)
    for value in values:
        counts[bisect_right(edges, value)] += 1
    return counts


class Rolling:
    def __init__(self, seconds):
        self._seconds, self._sum = seconds, 0
        self._all, self._high = deque(), deque()

    def add(self, time, value):
        if self._all and time < self._all[-1][0]:
            raise ValueError("time doesn't go back")
        self._all.append((time, value))
        self._sum += value
        while self._high and self._high[-1][1] <= value:
            self._high.pop()
        self._high.append((time, value))
        while self._all[0][0] <= time - self._seconds:
            self._sum -= self._all.popleft()[1]
        while self._high[0][0] <= time - self._seconds:
            self._high.popleft()

    def sum(self):
        return self._sum

    def count(self):
        return len(self._all)

    def highest(self):
        return self._high[0][1] if self._high else None
END_OF_FILE
cat > /app/logtools/joining.py <<'END_OF_FILE'
import heapq


def merge_logs(*logs):
    return heapq.merge(*logs, key=lambda entry: entry[0])


def join_lines(lines):
    message = None
    for line in lines:
        line = line.rstrip("\r\n")
        if not line.strip():
            continue
        if message is not None and line.startswith((" ", "\t", "Caused by:", "Traceback")):
            message += "\n" + line
            continue
        if message is not None:
            yield message
        message = line
    if message is not None:
        yield message


def shorten(lines, most=3):
    def rest(more):
        return f"(repeated {more} more time{'' if more == 1 else 's'})"

    before, count = None, 0
    for line in lines:
        if count and line == before:
            count += 1
        else:
            if count > most:
                yield rest(count - most)
            before, count = line, 1
        if count <= most:
            yield line
    if count > most:
        yield rest(count - most)
END_OF_FILE
cat > /app/logtools/private.py <<'END_OF_FILE'
import re

_WORDS = r"password|token|secret|api_key"
_VALUE = re.compile(rf"""((?:{_WORDS})["']?\s*[=:]\s*)(?:"[^"]*"|'[^']*'|[^\s"',;&]+)""", re.IGNORECASE)
_LOGIN = re.compile(r"""\b(Bearer|Basic) [^\s"']+""")
_MAIL = re.compile(r"[A-Za-z0-9._%+-]+@[A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)+")
_IP = re.compile(r"(?<![\d.])(?:\d{1,3}\.){3}\d{1,3}(?!\.?\d)")
_CARD = re.compile(r"(?<!\d)(?<!\d[ -])\d(?:[ -]?\d){12,15}(?![ -]?\d)")


def _hide(found):
    start, value = found[1], found[0][len(found[1]):]
    quote = value[0] if value[0] in "\"'" else ""
    return f"{start}{quote}***{quote}"


def _card(found):
    digits = [int(sign) for sign in found[0] if sign.isdigit()]
    doubled = [sum(divmod(2 * digit, 10)) if at % 2 else digit for at, digit in enumerate(reversed(digits))]
    return found[0] if sum(doubled) % 10 else "<card>"


def clean(text):
    text = _LOGIN.sub(r"\1 ***", text)
    text = _VALUE.sub(_hide, text)
    text = _MAIL.sub("<email>", text)
    text = _CARD.sub(_card, text)
    return _IP.sub(
        lambda found: "<ip>" if all(int(part) < 256 for part in found[0].split(".")) else found[0], text
    )


def clean_dict(data):
    if isinstance(data, dict):
        return {
            key: "***" if re.search(_WORDS, str(key), re.IGNORECASE) else clean_dict(value)
            for key, value in data.items()
        }
    if isinstance(data, (list, tuple)):
        return type(data)(clean_dict(value) for value in data)
    return clean(data) if isinstance(data, str) else data
END_OF_FILE
