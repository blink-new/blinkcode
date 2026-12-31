import re


def _bare(text):
    if not re.fullmatch(r"(?:[0-9][ -]?){9}[0-9Xx]|(?:[0-9][ -]?){12}[0-9]", text):
        return None
    bare = re.sub(r"[ -]", "", text).upper()
    if len(bare) == 10:
        total = sum((10 - at) * (10 if sign == "X" else int(sign)) for at, sign in enumerate(bare))
        return bare if total % 11 == 0 else None
    if bare[:3] not in ("978", "979"):
        return None
    return bare if bare[-1] == _last13(bare[:12]) else None


def _last13(twelve):
    total = sum(int(digit) * (3 if at % 2 else 1) for at, digit in enumerate(twelve))
    return str(-total % 10)


def is_isbn(text):
    return _bare(text) is not None


def to_isbn13(text):
    bare = _bare(text)
    if bare is None:
        raise ValueError(f"not an ISBN: {text!r}")
    if len(bare) == 13:
        return bare
    return "978" + bare[:9] + _last13("978" + bare[:9])


def to_isbn10(text):
    bare = _bare(text)
    if bare is None or bare.startswith("979") and len(bare) == 13:
        raise ValueError(f"no ISBN-10: {text!r}")
    if len(bare) == 10:
        return bare
    total = sum((10 - at) * int(digit) for at, digit in enumerate(bare[3:12]))
    last = -total % 11
    return bare[3:12] + ("X" if last == 10 else str(last))
