from itertools import cycle

_MORSE = dict(zip(
    "ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789",
    (".- -... -.-. -.. . ..-. --. .... .. .--- -.- .-.. -- -. --- .--. --.- .-. ... - ..- ...- .-- -..- "
     "-.-- --.. ----- .---- ..--- ...-- ....- ..... -.... --... ---.. ----.").split(),
))


def _move(letter, by):
    for first in "aA":
        if first <= letter <= chr(ord(first) + 25):
            return chr((ord(letter) - ord(first) + by) % 26 + ord(first))
    return letter


def shift(text, by):
    return "".join(_move(letter, by) for letter in text)


def vigenere(text, key, back=False):
    if not (key.isascii() and key.isalpha()):
        raise ValueError("the key must be letters")
    steps = cycle([(ord(letter) - 97) * (-1 if back else 1) for letter in key.lower()])
    return "".join(
        _move(letter, next(steps)) if letter.isascii() and letter.isalpha() else letter for letter in text
    )


def _places(size, count):
    if count < 1:
        raise ValueError("count must be at least 1")
    turn = max(1, 2 * count - 2)
    return sorted(range(size), key=lambda at: (min(at % turn, turn - at % turn), at))


def rail(text, count):
    return "".join(text[at] for at in _places(len(text), count))


def unrail(text, count):
    out = [""] * len(text)
    for sign, at in zip(text, _places(len(text), count)):
        out[at] = sign
    return "".join(out)


def morse(text):
    try:
        return " / ".join(" ".join(_MORSE[sign] for sign in word) for word in text.upper().split())
    except KeyError as error:
        raise ValueError(f"no code for {error.args[0]!r}") from None


def unmorse(text):
    known = {code: sign for sign, code in _MORSE.items()}
    if not text:
        return ""
    try:
        return " ".join("".join(known[code] for code in word.split(" ")) for word in text.split(" / "))
    except KeyError as error:
        raise ValueError(f"no sign for {error.args[0]!r}") from None
