import re

_SIGNS = {"USD": "$", "EUR": "€", "GBP": "£", "JPY": "¥", "CHF": "CHF"}
_LOCALES = {"en": (",", "."), "de": (".", ","), "fr": ("\u202f", ",")}


def format_money(cents, currency="USD", locale="en"):
    if currency not in _SIGNS or locale not in _LOCALES:
        raise ValueError("unknown currency or locale")
    group, point = _LOCALES[locale]
    sign, size = _SIGNS[currency], abs(cents)
    whole, rest = (size, None) if currency == "JPY" else divmod(size, 100)
    text = f"{whole:,}".replace(",", group)
    if rest is not None:
        text += f"{point}{rest:02}"
    if locale == "en":
        text = sign + (" " if len(sign) > 1 else "") + text
    else:
        text += "\u00a0" + sign
    return ("-" if cents < 0 else "") + text


def parse_money(text):
    bare = text.strip()
    negative = False
    if bare.startswith("(") and bare.endswith(")"):
        bare, negative = bare[1:-1].strip(), True
    signs = r"(?:\$|€|£|¥|CHF)"
    found = re.fullmatch(rf"(-?)\s*{signs}?\s*(-?)\s*([0-9.,]+)\s*{signs}?", bare)
    if not found or found[1] and found[2] or negative and (found[1] or found[2]):
        raise ValueError(f"not an amount: {text!r}")
    number = re.fullmatch(r"(.*?)(?:[.,]([0-9]{1,2}))?", found[3])
    whole, fraction = number[1], number[2] or ""
    if not re.fullmatch(r"[0-9]+|[0-9]{1,3}(?:,[0-9]{3})+|[0-9]{1,3}(?:\.[0-9]{3})+", whole):
        raise ValueError(f"not an amount: {text!r}")
    if fraction and len(whole) < len(found[3]) and found[3][len(whole)] in whole:
        raise ValueError(f"not an amount: {text!r}")
    cents = int(re.sub(r"[.,]", "", whole)) * 100 + int(fraction.ljust(2, "0") or 0)
    return -cents if negative or found[1] or found[2] else cents
