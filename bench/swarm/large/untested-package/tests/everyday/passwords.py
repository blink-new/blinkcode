def _longest(codes, step):
    best = now = 1
    for before, after in zip(codes, codes[1:]):
        now = now + 1 if after - before == step else 1
        best = max(best, now)
    return best if codes else 0


def _has_run(low):
    parts, part, kind = [], [], None
    for letter in low:
        this = "digit" if letter in "0123456789" else "letter" if "a" <= letter <= "z" else None
        if this != kind or this is None:
            parts.append(part)
            part = []
        kind = this
        if this:
            part.append(ord(letter))
    parts.append(part)
    return any(_longest(part, step) >= 4 for part in parts for step in (1, -1))


def problems(password, name="", forbidden=()):
    low, name = password.lower(), name.lower()
    checks = {
        "short": len(password) < 10,
        "long": len(password.encode("utf-8")) > 72,
        "case": password == password.lower() or password == password.upper(),
        "digit": not any(digit in password for digit in "0123456789"),
        "name": len(name) >= 3 and (name in low or name[::-1] in low),
        "repeat": _longest([ord(letter) for letter in password], 0) >= 4,
        "run": _has_run(low),
        "forbidden": low in {word.lower() for word in forbidden},
    }
    return [name for name, is_wrong in checks.items() if is_wrong]
