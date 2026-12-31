import re

_FORM = re.compile(
    r"v?(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)"
    r"(?:-([0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*))?(?:\+([0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*))?"
)


def parse_version(text):
    found = _FORM.fullmatch(text)
    if not found:
        raise ValueError(f"not a version: {text!r}")
    pre = []
    for part in found[4].split(".") if found[4] else []:
        if part.isdigit():
            if len(part) > 1 and part[0] == "0":
                raise ValueError(f"not a version: {text!r}")
            pre.append(int(part))
        else:
            pre.append(part)
    return int(found[1]), int(found[2]), int(found[3]), tuple(pre), found[5] or ""


def _key(version):
    major, minor, patch, pre, _ = version
    parts = tuple((0, part, "") if isinstance(part, int) else (1, 0, part) for part in pre)
    return (major, minor, patch, not pre, parts)


def compare(a, b):
    a, b = _key(parse_version(a)), _key(parse_version(b))
    return (a > b) - (a < b)


def satisfies(version, wanted):
    parsed = parse_version(version)
    key, conditions = _key(parsed), wanted.split()
    if not conditions:
        raise ValueError("no condition")
    named, fits = False, True
    for condition in conditions:
        if condition == "*":
            continue
        found = re.fullmatch(r"(>=|<=|>|<|=|\^|~)?(.*)", condition)
        limit = parse_version(found[2])
        low, sign = _key(limit), found[1] or "="
        named |= bool(limit[3]) and limit[:3] == parsed[:3]
        if sign in "^~":
            major, minor, patch = limit[:3]
            if sign == "~" or (major == 0 and minor > 0):
                top = (major, minor + 1, 0)
            elif major > 0:
                top = (major + 1, 0, 0)
            else:
                top = (0, 0, patch + 1)
            fits &= low <= key and parsed[:3] < top
        else:
            fits &= {">=": key >= low, "<=": key <= low, ">": key > low, "<": key < low, "=": key == low}[sign]
    return fits and (not parsed[3] or named)
