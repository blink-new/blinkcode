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
