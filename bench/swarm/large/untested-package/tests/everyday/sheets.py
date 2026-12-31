from calendar import monthrange
from datetime import date, timedelta

_MONTHS = (
    "January February March April May June July August September October November December".split()
)
_DAYS = "Mo Tu We Th Fr Sa Su".split()


def month_sheet(year, month, first=0):
    title = f"{_MONTHS[month - 1]} {year}"
    lines = [" " * ((21 - len(title)) // 2) + title, " ".join(_DAYS[first:] + _DAYS[:first])]
    start, count = monthrange(year, month)
    cells = ["  "] * ((start - first) % 7) + [f"{day:2}" for day in range(1, count + 1)]
    lines += [" ".join(cells[at:at + 7]).rstrip() for at in range(0, len(cells), 7)]
    return "\n".join(lines)


def week_number(day):
    return tuple(day.isocalendar()[:2])


def week_days(year, week):
    monday = date.fromisocalendar(year, week, 1)
    return [monday + timedelta(at) for at in range(7)]


def quarter(day, first_month=1):
    months = (day.month - first_month) % 12
    ends = day.year + (first_month > 1 and day.month >= first_month)
    return ends, months // 3 + 1
