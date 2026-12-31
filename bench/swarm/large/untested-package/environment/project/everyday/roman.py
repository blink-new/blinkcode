_SIGNS = [
    (1000, "M"), (900, "CM"), (500, "D"), (400, "CD"), (100, "C"), (90, "XC"),
    (50, "L"), (40, "XL"), (10, "X"), (9, "IX"), (5, "V"), (4, "IV"), (1, "I"),
]


def to_roman(number):
    if type(number) is not int or not 1 <= number <= 3999:
        raise ValueError(f"no Roman numeral for {number!r}")
    text = ""
    for value, sign in _SIGNS:
        count, number = divmod(number, value)
        text += sign * count
    return text


def from_roman(text):
    capital = text.upper()
    number, rest = 0, capital
    for value, sign in _SIGNS:
        while rest.startswith(sign):
            number += value
            rest = rest[len(sign):]
    if rest or not 1 <= number <= 3999 or to_roman(number) != capital:
        raise ValueError(f"not a Roman numeral: {text!r}")
    return number
