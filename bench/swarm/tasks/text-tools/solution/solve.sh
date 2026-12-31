#!/bin/sh
# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
cat > /app/texttools/slugs.py <<'END_OF_FILE'
import re
import unicodedata

_MORE = {"ß": "ss", "æ": "ae", "Æ": "ae", "ø": "o", "Ø": "o"}


def slugify(text, max_length=None):
    text = "".join(_MORE.get(letter, letter) for letter in text)
    text = unicodedata.normalize("NFKD", text)
    text = "".join(letter for letter in text if not unicodedata.combining(letter)).lower()
    slug = re.sub(r"[^a-z0-9]+", "-", text).strip("-")
    if max_length is not None and len(slug) > max_length:
        cut = slug[: max_length + 1].rfind("-")
        slug = slug[:cut] if cut > 0 else slug[:max_length]
    return slug or "n-a"


def unique_slug(text, taken):
    base = slugify(text)
    slug, number = base, 1
    while slug in taken:
        number += 1
        slug = f"{base}-{number}"
    return slug
END_OF_FILE
cat > /app/texttools/wrapping.py <<'END_OF_FILE'
def wrap(text, width):
    if width < 1:
        raise ValueError("width must be at least 1")
    lines, line = [], ""
    for word in text.split():
        if line and len(line) + 1 + len(word) <= width:
            line += " " + word
            continue
        if line:
            lines.append(line)
        while len(word) > width:
            lines.append(word[:width])
            word = word[width:]
        line = word
    if line:
        lines.append(line)
    return lines


def justify(text, width):
    lines = wrap(text, width)
    done = []
    for line in lines[:-1]:
        words = line.split()
        gaps = len(words) - 1
        if gaps:
            spaces = width - sum(map(len, words))
            each, more = divmod(spaces, gaps)
            line = "".join(
                word + " " * (each + (at < more)) for at, word in enumerate(words[:-1])
            ) + words[-1]
        done.append(line)
    return done + lines[-1:]
END_OF_FILE
cat > /app/texttools/distance.py <<'END_OF_FILE'
def distance(a, b):
    before, last = None, list(range(len(b) + 1))
    for i, x in enumerate(a, 1):
        row = [i]
        for j, y in enumerate(b, 1):
            best = min(last[j] + 1, row[j - 1] + 1, last[j - 1] + (x != y))
            if i > 1 and j > 1 and x == b[j - 2] and a[i - 2] == y:
                best = min(best, before[j - 2] + 1)
            row.append(best)
        before, last = last, row
    return last[-1]


def closest(word, choices, most=2):
    word = word.lower()
    found = []
    for at, choice in enumerate(choices):
        if abs(len(choice) - len(word)) > most:
            continue
        far = distance(word, choice.lower())
        if far <= most:
            found.append((far, at, choice))
    return [choice for _, _, choice in sorted(found)]
END_OF_FILE
cat > /app/texttools/roman.py <<'END_OF_FILE'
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
END_OF_FILE
cat > /app/texttools/tables.py <<'END_OF_FILE'
def render(rows, header=None, align=None):
    table = [["" if cell is None else str(cell) for cell in row] for row in rows]
    if header is not None:
        table.insert(0, [str(name) for name in header])
    if not table:
        return ""
    count = max(map(len, table))
    table = [row + [""] * (count - len(row)) for row in table]
    align = (align or "").ljust(count, "l")
    if set(align) - set("lrc"):
        raise ValueError(f"unknown alignment in {align!r}")
    widths = [max(len(row[at]) for row in table) for at in range(count)]
    if header is not None:
        table.insert(1, ["-" * width for width in widths])

    def cell(text, width, how):
        if how == "r":
            return text.rjust(width)
        if how == "c":
            left = (width - len(text)) // 2
            return (" " * left + text).ljust(width)
        return text.ljust(width)

    return "\n".join(
        "  ".join(cell(*parts) for parts in zip(row, widths, align)).rstrip() for row in table
    )
END_OF_FILE
