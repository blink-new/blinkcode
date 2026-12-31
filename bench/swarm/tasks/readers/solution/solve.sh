#!/bin/sh
# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
cat > /app/readers/ini.py <<'END_OF_FILE'
def _value(text):
    if len(text) < 2 or text[0] != '"' or text[-1] != '"':
        return text
    out, at, inner = "", 0, text[1:-1]
    signs = {'"': '"', "\\": "\\", "n": "\n"}
    while at < len(inner):
        if inner[at] == "\\" and at + 1 < len(inner) and inner[at + 1] in signs:
            out += signs[inner[at + 1]]
            at += 2
        else:
            out += inner[at]
            at += 1
    return out


def parse(text):
    result, section, raw, last = {}, "", {}, None
    for number, line in enumerate(text.splitlines(), 1):
        bare = line.strip()
        if not bare or bare[0] in "#;":
            continue
        if line[0] in " \t" and last is not None:
            raw[last] += "\n" + bare
            continue
        if bare[0] == "[":
            if bare[-1] != "]":
                raise ValueError(f"line {number}: the section has no ]")
            section, last = bare[1:-1].strip(), None
            result.setdefault(section, None)
            continue
        places = [bare.find(sign) for sign in "=:" if sign in bare]
        if not places:
            raise ValueError(f"line {number}: neither = nor :")
        at = min(places)
        key = bare[:at].strip().lower()
        if not key:
            raise ValueError(f"line {number}: the key is empty")
        last = (section, key)
        if last in raw:
            raise ValueError(f"line {number}: {key} is there twice")
        raw[last] = bare[at + 1:].strip()
    done = {name: {} for name in result}
    for (section, key), value in raw.items():
        done.setdefault(section, {})[key] = _value(value)
    return done
END_OF_FILE
cat > /app/readers/rows.py <<'END_OF_FILE'
def read_rows(text, separator=","):
    text = text.replace("\r\n", "\n").replace("\r", "\n")
    rows, row, at, line = [], [], 0, 1
    if not text:
        return rows
    while True:
        began = line
        if text.startswith('"', at):
            field, at = "", at + 1
            while True:
                end = text.find('"', at)
                if end < 0:
                    raise ValueError(f"line {began}: the quote is never closed")
                field += text[at:end]
                line += text.count("\n", at, end)
                at = end + 1
                if not text.startswith('"', at):
                    break
                field += '"'
                at += 1
            if at < len(text) and text[at] not in (separator, "\n"):
                raise ValueError(f"line {began}: text after a closing quote")
        else:
            end = at
            while end < len(text) and text[end] not in (separator, "\n"):
                if text[end] == '"':
                    raise ValueError(f"line {began}: a quote in the middle of a field")
                end += 1
            field, at = text[at:end], end
        row.append(field)
        if at < len(text) and text[at] == separator:
            at += 1
            continue
        rows.append(row)
        row, at, line = [], at + 1, line + 1
        if at >= len(text):
            return rows


def write_rows(rows, separator=","):
    def field(value):
        value = "" if value is None else str(value)
        needs = any(sign in value for sign in (separator, '"', "\n", "\r")) or value != value.strip(" ")
        return '"' + value.replace('"', '""') + '"' if needs else value

    return "".join(separator.join(map(field, row)) + "\n" for row in rows)
END_OF_FILE
cat > /app/readers/durations.py <<'END_OF_FILE'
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
END_OF_FILE
cat > /app/readers/versions.py <<'END_OF_FILE'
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
END_OF_FILE
cat > /app/readers/queries.py <<'END_OF_FILE'
import re

_PLAIN = set(b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789-._~")


def _decode(text):
    data = text.replace("+", " ").encode("utf-8")
    data = re.sub(rb"%([0-9A-Fa-f]{2})", lambda found: bytes([int(found[1], 16)]), data)
    return data.decode("utf-8", "replace")


def _encode(text):
    return "".join(
        chr(byte) if byte in _PLAIN else "+" if byte == 32 else f"%{byte:02X}"
        for byte in text.encode("utf-8")
    )


def parse_query(text):
    result = {}
    for pair in text.removeprefix("?").split("&"):
        if not pair:
            continue
        name, _, value = pair.partition("=")
        name, value = _decode(name), _decode(value)
        is_list = name.endswith("[]")
        name = name[:-2] if is_list else name
        inner = re.fullmatch(r"([^\[\]]+)((?:\[[^\[\]]+\])*)", name)
        path = [inner[1], *re.findall(r"\[([^\[\]]+)\]", inner[2])] if inner else [name]
        if len(path) > 6:
            raise ValueError(f"{name} is too deep")
        place = result
        for step in path[:-1]:
            place = place.setdefault(step, {})
            if not isinstance(place, dict):
                raise ValueError(f"{step} is a value and a group")
        last = path[-1]
        before = place.get(last)
        if isinstance(before, dict) or (before is not None and isinstance(before, list) != is_list):
            raise ValueError(f"{name} is used in two ways")
        if is_list:
            place.setdefault(last, []).append(value)
        else:
            place[last] = value
    return result


def build_query(data):
    pairs = []

    def add(name, value):
        if value is None:
            return
        if isinstance(value, dict):
            for key, inner in value.items():
                add(f"{name}[{_encode(str(key))}]" if name else _encode(str(key)), inner)
        elif isinstance(value, (list, tuple)):
            for inner in value:
                add(f"{name}[]", inner)
        else:
            text = str(value).lower() if isinstance(value, bool) else str(value)
            pairs.append(f"{name}={_encode(text)}")

    add("", data)
    return "&".join(pairs)
END_OF_FILE
