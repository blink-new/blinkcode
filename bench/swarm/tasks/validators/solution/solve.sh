#!/bin/sh
# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
cat > /app/validators/cards.py <<'END_OF_FILE'
import re


def _digits(text):
    if not re.fullmatch(r"[0-9]+(?:(?: [0-9]+)*|(?:-[0-9]+)*)", text):
        return None
    digits = re.sub(r"[ -]", "", text)
    if not 12 <= len(digits) <= 19:
        return None
    total = 0
    for at, digit in enumerate(reversed(digits)):
        value = int(digit) * (1 + at % 2)
        total += value - 9 if value > 9 else value
    return digits if total % 10 == 0 else None


def is_card(text):
    return _digits(text) is not None


def brand(text):
    digits = _digits(text)
    if digits is None:
        return None
    size, two, three, four = len(digits), int(digits[:2]), int(digits[:3]), int(digits[:4])
    if digits[0] == "4" and size in (13, 16, 19):
        return "visa"
    if size == 16 and (51 <= two <= 55 or 2221 <= four <= 2720):
        return "mastercard"
    if size == 15 and two in (34, 37):
        return "amex"
    if size == 16 and (four == 6011 or two == 65 or 644 <= three <= 649):
        return "discover"
    return None


def mask(text):
    digits = _digits(text)
    if digits is None:
        raise ValueError("not a card number")
    hidden = len(digits) - 4
    out = ""
    for letter in text:
        if letter.isdigit() and hidden:
            letter, hidden = "*", hidden - 1
        out += letter
    return out
END_OF_FILE
cat > /app/validators/books.py <<'END_OF_FILE'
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
END_OF_FILE
cat > /app/validators/accounts.py <<'END_OF_FILE'
import re

_SIZES = {"DE": 22, "FR": 27, "GB": 22, "NL": 18, "ES": 24, "CH": 21, "NO": 15, "BE": 16}


def _rest(text):
    turned = text[4:] + text[:4]
    return int("".join(str(int(sign, 36)) for sign in turned)) % 97


def _bare(text):
    if not re.fullmatch(r"[A-Za-z0-9]+(?: [A-Za-z0-9]+)*", text):
        return None
    bare = text.replace(" ", "").upper()
    if not re.fullmatch(r"[A-Z]{2}[0-9]{2}[A-Z0-9]{11,30}", bare):
        return None
    if len(bare) != _SIZES.get(bare[:2], len(bare)) or _rest(bare) != 1:
        return None
    return bare


def is_iban(text):
    return _bare(text) is not None


def format_iban(text):
    bare = _bare(text)
    if bare is None:
        raise ValueError("not an IBAN")
    return " ".join(bare[at:at + 4] for at in range(0, len(bare), 4))


def make_iban(country, account):
    country, account = country.upper(), account.replace(" ", "").upper()
    check = 98 - _rest(f"{country}00{account}")
    made = f"{country}{check:02}{account}"
    if _bare(made) is None:
        raise ValueError("no IBAN can be made of this")
    return made
END_OF_FILE
cat > /app/validators/addresses.py <<'END_OF_FILE'
import re


def parse_ipv4(text):
    parts = text.split(".")
    if len(parts) != 4 or not all(re.fullmatch(r"0|[1-9][0-9]{0,2}", part) for part in parts):
        raise ValueError(f"not an address: {text!r}")
    number = 0
    for part in parts:
        if int(part) > 255:
            raise ValueError(f"not an address: {text!r}")
        number = number * 256 + int(part)
    return number


def format_ipv4(number):
    if not 0 <= number < 2**32:
        raise ValueError("out of range")
    return ".".join(str(number >> shift & 255) for shift in (24, 16, 8, 0))


def _network(text):
    address, slash, length = text.partition("/")
    if slash and not re.fullmatch(r"0|[1-9][0-9]?", length):
        raise ValueError(f"not a network: {text!r}")
    start, length = parse_ipv4(address), int(length) if slash else 32
    if length > 32 or start % 2 ** (32 - length):
        raise ValueError(f"not a network: {text!r}")
    return start, length


def in_network(address, network):
    start, length = _network(network)
    return parse_ipv4(address) >> (32 - length) == start >> (32 - length)


def merge(networks):
    kept = []
    for start, length in sorted({_network(network) for network in networks}):
        if kept and start < kept[-1][0] + 2 ** (32 - kept[-1][1]):
            continue
        kept.append((start, length))
        while len(kept) > 1:
            (first, one), (second, two) = kept[-2:]
            if one != two or first % 2 ** (33 - one) or second != first + 2 ** (32 - one):
                break
            kept[-2:] = [(first, one - 1)]
    return [f"{format_ipv4(start)}/{length}" for start, length in kept]
END_OF_FILE
cat > /app/validators/passwords.py <<'END_OF_FILE'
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
END_OF_FILE
cat > /app/validators/names.py <<'END_OF_FILE'
import re

_PART = r"[A-Za-z0-9](?:[A-Za-z0-9-]{0,61}[A-Za-z0-9])?"
_HOST = re.compile(rf"{_PART}(?:\.{_PART})*")
_WORD = r"[A-Za-z0-9!#$%&'*+/=?^_`{|}~-]+"
_BEFORE = re.compile(rf"{_WORD}(?:\.{_WORD})*")
_DOUBLE = {"co.uk", "com.au", "co.jp", "com.br"}


def is_host(text):
    text = text.removesuffix(".")
    if len(text) > 253 or not _HOST.fullmatch(text):
        return False
    return re.fullmatch(r"[0-9]+", text.rpartition(".")[2]) is None


def is_email(text):
    if text.count("@") != 1 or len(text) > 254:
        return False
    before, _, host = text.partition("@")
    if len(before) > 64 or not _BEFORE.fullmatch(before):
        return False
    return "." in host and not host.endswith(".") and is_host(host)


def split_host(text):
    if not is_host(text):
        raise ValueError(f"not a host: {text!r}")
    parts = text.removesuffix(".").lower().split(".")
    count = 3 if ".".join(parts[-2:]) in _DOUBLE else 2
    if len(parts) < count:
        raise ValueError(f"no domain in {text!r}")
    return ".".join(parts[:-count]), ".".join(parts[-count:])
END_OF_FILE
