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
