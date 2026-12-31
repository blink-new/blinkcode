import re
from fractions import Fraction

_SIGNS = {
    "⅛": Fraction(1, 8), "¼": Fraction(1, 4), "⅓": Fraction(1, 3), "⅜": Fraction(3, 8), "½": Fraction(1, 2),
    "⅝": Fraction(5, 8), "⅔": Fraction(2, 3), "¾": Fraction(3, 4), "⅞": Fraction(7, 8),
}
_ONE = rf"(?:[0-9]+\s+[0-9]+/[0-9]+|[0-9]+/[0-9]+|[0-9]+\s?[{''.join(_SIGNS)}]|[{''.join(_SIGNS)}]|[0-9]+\.[0-9]+|[0-9]+)"
_AMOUNT = re.compile(rf"({_ONE})(?:\s*(?:[-–]|\bto\b)\s*({_ONE}))?(?![0-9/.]*[0-9/])\s*(.*)", re.DOTALL)


def _number(text):
    total = Fraction(0)
    for part in re.findall(rf"[0-9]+/[0-9]+|[0-9.]+|[{''.join(_SIGNS)}]", text):
        if part in _SIGNS:
            total += _SIGNS[part]
        elif re.search(r"/0+$", part):
            raise ValueError(f"{part} is no number")
        else:
            total += Fraction(part)
    return total


def parse(text):
    text = text.strip()
    found = _AMOUNT.fullmatch(text)
    if not found:
        if re.match(rf"[0-9{''.join(_SIGNS)}]", text):
            raise ValueError(f"can't read {text!r}")
        return None, None, text
    low = _number(found[1])
    high = _number(found[2]) if found[2] else low
    if high < low:
        raise ValueError(f"the range goes down: {text!r}")
    return low, high, found[3].strip()


def show(value):
    value = Fraction(value)
    if value < 0:
        raise ValueError("there is no amount below zero")
    if value >= 10:
        return str((2 * value + 1) // 2)
    whole, rest = divmod(value, 1)
    choices = [(Fraction(0), ""), *((part, sign) for sign, part in _SIGNS.items()), (Fraction(1), "up")]
    if whole == 0 and rest:
        choices = choices[1:]
    part, sign = min(choices, key=lambda choice: (abs(choice[0] - rest), -choice[0]))
    if sign == "up":
        whole, sign = whole + 1, ""
    return f"{whole or ''}{sign}" if sign else str(whole)


def show_range(low, high):
    one, two = show(low), show(high)
    return one if one == two else f"{one}–{two}"
