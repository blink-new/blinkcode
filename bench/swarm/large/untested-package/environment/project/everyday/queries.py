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
