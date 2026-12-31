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
