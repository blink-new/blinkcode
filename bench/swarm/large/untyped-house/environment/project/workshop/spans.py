from calendar import monthrange
from datetime import date


def age(born, today):
    if born > today:
        raise ValueError("not born yet")
    return today.year - born.year - ((today.month, today.day) < (born.month, born.day))


def add_months(day, months):
    total = day.year * 12 + day.month - 1 + months
    year, month = total // 12, total % 12 + 1
    return date(year, month, min(day.day, monthrange(year, month)[1]))


def months_between(a, b):
    if b < a:
        return -months_between(b, a)
    months = (b.year - a.year) * 12 + b.month - a.month
    return months - (add_months(a, months) > b)


def describe(a, b):
    if b < a:
        raise ValueError("the end is before the start")
    months = months_between(a, b)
    counts = [(months // 12, "year"), (months % 12, "month"), ((b - add_months(a, months)).days, "day")]
    parts = [f"{count} {name}{'' if count == 1 else 's'}" for count, name in counts if count]
    return ", ".join(parts) or "0 days"
