#!/bin/sh
# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
cat > /app/dates/feasts.py <<'END_OF_FILE'
from datetime import date, timedelta


def easter(year):
    if year < 1583:
        raise ValueError("the Gregorian calendar begins later")
    a, b, c = year % 19, year // 100, year % 100
    d = (19 * a + b - b // 4 - (b - (b + 8) // 25 + 1) // 3 + 15) % 30
    e = (32 + 2 * (b % 4) + 2 * (c // 4) - d - c % 4) % 7
    f = d + e - 7 * ((a + 11 * d + 22 * e) // 451) + 114
    return date(year, f // 31, f % 31 + 1)


def nth_weekday(year, month, weekday, nth):
    if nth == 0 or not 0 <= weekday <= 6:
        raise ValueError("no such day")
    if nth > 0:
        first = date(year, month, 1)
        day = first + timedelta((weekday - first.weekday()) % 7 + 7 * (nth - 1))
    else:
        after = date(year + month // 12, month % 12 + 1, 1) - timedelta(1)
        day = after - timedelta((after.weekday() - weekday) % 7 + 7 * (-nth - 1))
    if (day.year, day.month) != (year, month):
        raise ValueError("no such day")
    return day


def us_holidays(year):
    fixed = {"New Year's Day": (1, 1), "Independence Day": (7, 4), "Veterans Day": (11, 11), "Christmas Day": (12, 25)}
    if year >= 2021:
        fixed["Juneteenth"] = (6, 19)
    days = {
        nth_weekday(year, 1, 0, 3): "Martin Luther King Jr. Day",
        nth_weekday(year, 2, 0, 3): "Presidents' Day",
        nth_weekday(year, 5, 0, -1): "Memorial Day",
        nth_weekday(year, 9, 0, 1): "Labor Day",
        nth_weekday(year, 10, 0, 2): "Columbus Day",
        nth_weekday(year, 11, 3, 4): "Thanksgiving",
    }
    for name, (month, day) in fixed.items():
        days[date(year, month, day)] = name
    # The next year's first day can be observed in this one.
    for name, day in [(name, date(year, *day)) for name, day in fixed.items()] + [("New Year's Day", date(year + 1, 1, 1))]:
        shift = {5: -1, 6: 1}.get(day.weekday())
        if shift and (day + timedelta(shift)).year == year:
            days[day + timedelta(shift)] = f"{name} (observed)"
    return days
END_OF_FILE
cat > /app/dates/workdays.py <<'END_OF_FILE'
from datetime import timedelta


def is_workday(day, holidays=()):
    return day.weekday() < 5 and day not in set(holidays)


def add_workdays(day, count, holidays=()):
    holidays = set(holidays)
    step = timedelta(-1 if count < 0 else 1)
    if count == 0:
        while not is_workday(day, holidays):
            day += step
        return day
    left = abs(count)
    while left:
        day += step
        left -= is_workday(day, holidays)
    return day


def workdays_between(start, end, holidays=()):
    if end < start:
        return -workdays_between(end, start, holidays)
    weeks, rest = divmod((end - start).days, 7)
    count = weeks * 5 + sum((start.weekday() + at) % 7 < 5 for at in range(rest))
    return count - sum(day.weekday() < 5 and start <= day < end for day in set(holidays))
END_OF_FILE
cat > /app/dates/repeats.py <<'END_OF_FILE'
from datetime import date, datetime, timedelta

_DAYS = ["MO", "TU", "WE", "TH", "FR", "SA", "SU"]


def _read(rule):
    parts = {}
    for part in rule.split(";"):
        key, sign, value = part.partition("=")
        if not sign or key in parts or key not in ("FREQ", "INTERVAL", "COUNT", "UNTIL", "BYDAY"):
            raise ValueError(f"can't read {part!r}")
        parts[key] = value
    if parts.get("FREQ") not in ("DAILY", "WEEKLY", "MONTHLY", "YEARLY"):
        raise ValueError("no frequency")
    for key in ("INTERVAL", "COUNT"):
        if key in parts:
            if not (parts[key].isascii() and parts[key].isdigit() and int(parts[key]) > 0):
                raise ValueError(f"{key} must be a number above 0")
            parts[key] = int(parts[key])
    if "UNTIL" in parts:
        if "COUNT" in parts or len(parts["UNTIL"]) != 8:
            raise ValueError("UNTIL doesn't fit")
        parts["UNTIL"] = datetime.strptime(parts["UNTIL"], "%Y%m%d").date()
    if "BYDAY" in parts:
        days = parts["BYDAY"].split(",")
        if parts["FREQ"] != "WEEKLY" or not set(days) <= set(_DAYS):
            raise ValueError("BYDAY doesn't fit")
        parts["BYDAY"] = sorted({_DAYS.index(day) for day in days})
    return parts


def _all(parts, start):
    step, at = parts.get("INTERVAL", 1), 0
    monday = start - timedelta(start.weekday())
    while True:
        if parts["FREQ"] == "DAILY":
            yield start + timedelta(at)
        elif parts["FREQ"] == "WEEKLY":
            for day in parts.get("BYDAY", [start.weekday()]):
                yield monday + timedelta(7 * at + day)
        else:
            months = start.month - 1 + (at if parts["FREQ"] == "MONTHLY" else 12 * at)
            try:
                yield date(start.year + months // 12, months % 12 + 1, start.day)
            except ValueError:
                if start.year + months // 12 > date.max.year:
                    return
        at += step


def occurrences(rule, start, limit):
    parts, found = _read(rule), []
    limit = min(limit, parts.get("COUNT", limit))
    if limit <= 0:
        return found
    for day in _all(parts, start):
        if day < start:
            continue
        if "UNTIL" in parts and day > parts["UNTIL"]:
            break
        found.append(day)
        if len(found) >= limit:
            break
    return found
END_OF_FILE
cat > /app/dates/spans.py <<'END_OF_FILE'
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
END_OF_FILE
cat > /app/dates/sheets.py <<'END_OF_FILE'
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
END_OF_FILE
