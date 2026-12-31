import re

_UNITS = {"w": 604800, "d": 86400, "h": 3600, "m": 60, "s": 1, "ms": 0.001}
_PART = re.compile(r"\s*(\d+(?:\.\d+)?)\s*(ms|w|d|h|m|s)", re.IGNORECASE)


def parse_duration(text):
    rest = text.strip()
    sign = -1 if rest.startswith("-") else 1
    rest = rest[1:] if sign < 0 else rest
    if re.fullmatch(r"\d+(\.\d+)?", rest):
        return sign * float(rest)
    total, order, at, had_fraction = 0.0, -1, 0, False
    names = list(_UNITS)
    while at < len(rest):
        found = _PART.match(rest, at)
        if not found or had_fraction:
            raise ValueError(f"not a duration: {text!r}")
        place = names.index(found[2].lower())
        if place <= order:
            raise ValueError(f"the units are out of order: {text!r}")
        order, at = place, found.end()
        had_fraction = "." in found[1]
        total += float(found[1]) * _UNITS[names[place]]
    if order < 0:
        raise ValueError(f"not a duration: {text!r}")
    return sign * total


def format_duration(seconds):
    left = int(abs(seconds) * 1000 + 0.5)
    parts = []
    for name, size in [("d", 86400000), ("h", 3600000), ("m", 60000), ("s", 1000), ("ms", 1)]:
        count, left = divmod(left, size)
        if count:
            parts.append(f"{count}{name}")
    if not parts:
        return "0s"
    return ("-" if seconds < 0 else "") + " ".join(parts)
