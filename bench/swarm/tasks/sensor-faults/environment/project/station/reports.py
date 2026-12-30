from decimal import ROUND_HALF_UP, Decimal


def _number(value):
    text = str(Decimal(str(value)).quantize(Decimal("0.1"), ROUND_HALF_UP))
    return text


def _sign(before, now):
    if before is None or now is None:
        return ""
    change = Decimal(str(before)) - Decimal(str(now))
    return "^" if change >= Decimal("0.5") else "v" if change <= Decimal("-0.5") else "="


def table(rows):
    rows = sorted(rows, key=lambda row: (row[2], row[0]))
    width = max((len(name) for name, _, _ in rows), default=0)
    return [
        f"{name:{width}}  {'-' if now is None else _number(now):>6} {_sign(before, now)}".rstrip()
        for name, before, now in rows
    ]


def summary(rows):
    known = [Decimal(str(now)) for _, _, now in rows if now is not None]
    mean = _number(sum(known) / len(known)) if known else "-"
    count = len(rows)
    return f"{count} station{'' if count == 1 else 's'}, mean {mean}, {count - len(known)} missing"
