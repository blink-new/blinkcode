import re
from fractions import Fraction

_UNITS = r"(seconds?|secs?|minutes?|mins?|hours?|hrs?|h)\b"
_NUMBER = r"(?:[0-9]+\s+[0-9]+/[0-9]+|[0-9]+/[0-9]+|[0-9]+(?:\.[0-9]+)?|\bhalf\s+an?\b|\ban?\b)"
_TIME = re.compile(rf"({_NUMBER})(?:\s*(?:-|–|\bto\b)\s*({_NUMBER}))?\s*{_UNITS}", re.IGNORECASE)


def _number(text):
    text = text.lower()
    if text.startswith("half"):
        return Fraction(1, 2)
    return Fraction(1) if text in ("a", "an") else sum(map(Fraction, text.split()))


def parse_times(text):
    found, last, before = [], None, None
    for match in _TIME.finditer(text):
        size = {"s": 1, "m": 60, "h": 3600}[match[3][0].lower()]
        low = _number(match[1]) * size
        high = _number(match[2]) * size if match[2] else low
        between = text[last:match.start()] if last is not None else ""
        if last is not None and size < before and re.fullmatch(r"\s+(?:and\s+)?", between):
            found[-1] = (found[-1][0] + low, found[-1][1] + high)
        else:
            found.append((low, high))
        last, before = match.end(), size
    return found


def schedule(dishes, ready):
    busy, plans = [], {}
    for dish, steps in dishes.items():
        end, plan = ready, []
        for name, seconds, needs_hands in reversed(steps):
            if seconds < 0:
                raise ValueError(f"{name} takes no time")
            start = end - seconds
            if needs_hands and seconds:
                # From the latest one on: a step before it may still be in the way.
                for from_, to in sorted(busy, reverse=True):
                    if from_ < start + seconds and start < to:
                        start = from_ - seconds
                busy.append((start, start + seconds))
            plan.append((name, start, start + seconds))
            end = start
        plans[dish] = plan[::-1]
    return plans
