#!/bin/sh
# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
cat > /app/money/splitting.py <<'END_OF_FILE'
def split(cents, count):
    if count < 1:
        raise ValueError("count must be at least 1")
    return by_weight(cents, [1] * count)


def by_weight(cents, weights):
    weights = list(weights)
    total = sum(weights)
    if total <= 0 or min(weights) < 0:
        raise ValueError("weights must not be negative, nor all zero")
    sign, size = (-1 if cents < 0 else 1), abs(cents)
    parts = [size * weight // total for weight in weights]
    rests = [size * weight % total for weight in weights]
    order = sorted(range(len(weights)), key=lambda at: -rests[at])
    for at in order[: size - sum(parts)]:
        parts[at] += 1
    return [sign * part for part in parts]
END_OF_FILE
cat > /app/money/writing.py <<'END_OF_FILE'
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
END_OF_FILE
cat > /app/money/loans.py <<'END_OF_FILE'
from decimal import ROUND_CEILING, ROUND_HALF_UP, Decimal, localcontext


def _rate(cents, yearly_percent, months):
    if isinstance(yearly_percent, float):
        raise TypeError("a float can't hold a rate exactly")
    rate = Decimal(yearly_percent)
    if cents < 1 or months < 1 or rate < 0:
        raise ValueError("nothing to pay back")
    return rate / 1200


def payment(cents, yearly_percent, months):
    with localcontext() as context:
        context.prec = 50
        rate = _rate(cents, yearly_percent, months)
        if rate == 0:
            return -(-cents // months)
        exact = cents * rate / (1 - (1 + rate) ** -months)
        return int(exact.quantize(Decimal(1), ROUND_CEILING))


def schedule(cents, yearly_percent, months):
    each = payment(cents, yearly_percent, months)
    rows, left = [], cents
    with localcontext() as context:
        context.prec = 50
        rate = _rate(cents, yearly_percent, months)
        for month in range(1, months + 1):
            interest = int((left * rate).quantize(Decimal(1), ROUND_HALF_UP))
            paid = left + interest if month == months else min(each, left + interest)
            left -= paid - interest
            rows.append({
                "month": month, "interest": interest, "principal": paid - interest, "payment": paid, "left": left,
            })
            if left == 0:
                break
    return rows
END_OF_FILE
cat > /app/money/taxes.py <<'END_OF_FILE'
from fractions import Fraction
from math import floor


def _round(exact):
    size = floor(abs(exact) + Fraction(1, 2))
    return -size if exact < 0 else size


def income_tax(cents, brackets):
    brackets = sorted((start, Fraction(str(percent))) for start, percent in brackets)
    starts = [start for start, _ in brackets]
    if cents < 0 or len(set(starts)) != len(starts):
        raise ValueError("wrong income or brackets")
    total = Fraction(0)
    for (start, percent), end in zip(brackets, starts[1:] + [cents]):
        total += max(0, min(cents, max(end, start)) - start) * percent / 100
    return _round(total)


def sales_tax(lines, percent, included=False):
    total, percent = sum(lines), Fraction(str(percent))
    if included:
        net = _round(total * 100 / (100 + percent))
        return net, total - net, total
    tax = _round(total * percent / 100)
    return total, tax, total + tax


def per_line(lines, percent):
    exact = [line * Fraction(str(percent)) / 100 for line in lines]
    parts = [floor(tax) for tax in exact]
    order = sorted(range(len(parts)), key=lambda at: parts[at] - exact[at])
    for at in order[: _round(sum(exact)) - sum(parts)]:
        parts[at] += 1
    return parts
END_OF_FILE
cat > /app/money/ledger.py <<'END_OF_FILE'
class Ledger:
    def __init__(self):
        self._entries = []
        self._reversed = set()

    def post(self, day, lines, note=""):
        lines = [(account, cents) for account, cents in lines]
        if len(lines) < 2 or sum(cents for _, cents in lines) or not all(cents for _, cents in lines):
            raise ValueError("the entry doesn't balance")
        self._entries.append((day, lines, note))
        return len(self._entries)

    def balance(self, account, until=None):
        return sum(
            self._of(lines, account) for day, lines, _ in self._entries if until is None or day <= until
        )

    def trial(self, until=None):
        totals = {}
        for day, lines, _ in self._entries:
            if until is None or day <= until:
                for account, cents in lines:
                    totals[account] = totals.get(account, 0) + cents
        return {account: totals[account] for account in sorted(totals) if totals[account]}

    def reverse(self, number, day):
        if not 1 <= number <= len(self._entries) or number in self._reversed:
            raise ValueError(f"entry {number} can't be reversed")
        _, lines, note = self._entries[number - 1]
        self._reversed.add(number)
        return self.post(day, [(account, -cents) for account, cents in lines], note)

    def statement(self, account):
        rows, balance = [], 0
        entries = [(day, number, lines) for number, (day, lines, _) in enumerate(self._entries, 1)]
        for day, number, lines in sorted(entries, key=lambda entry: entry[:2]):
            cents = self._of(lines, account)
            if cents:
                balance += cents
                rows.append((day, number, cents, balance))
        return rows

    @staticmethod
    def _of(lines, account):
        return sum(cents for name, cents in lines if name == account or name.startswith(account + ":"))
END_OF_FILE
