from datetime import datetime, timedelta

_MONTHS = "jan feb mar apr may jun jul aug sep oct nov dec".split()
_DAYS = "sun mon tue wed thu fri sat".split()
_SHORT = {
    "@hourly": "0 * * * *", "@daily": "0 0 * * *", "@weekly": "0 0 * * 0", "@monthly": "0 0 1 * *",
    "@yearly": "0 0 1 1 *",
}
_FIELDS = [(0, 59, []), (0, 23, []), (1, 31, []), (1, 12, _MONTHS), (0, 7, _DAYS)]


def _number(text, low, high, names):
    if text.lower() in names:
        return names.index(text.lower()) + low
    if not (text.isascii() and text.isdigit()) or not low <= int(text) <= high:
        raise ValueError(f"{text!r} doesn't fit")
    return int(text)


def _field(text, low, high, names):
    found = set()
    for part in text.split(","):
        span, slash, step = part.partition("/")
        if slash and (not (step.isascii() and step.isdigit()) or int(step) == 0):
            raise ValueError(f"{part!r} has a wrong step")
        if span == "*":
            first, last = low, high
        elif "-" in span:
            first, last = (_number(end, low, high, names) for end in span.split("-", 1))
            if first > last:
                raise ValueError(f"{part!r} goes backwards")
        else:
            first = _number(span, low, high, names)
            last = high if slash else first
        found.update(range(first, last + 1, int(step) if slash else 1))
    return found


def _split(text):
    fields = _SHORT.get(text.strip().lower(), text).split()
    if len(fields) != 5:
        raise ValueError("there must be five fields")
    return fields


def parse_cron(text):
    found = [_field(field, *about) for field, about in zip(_split(text), _FIELDS)]
    found[4] = {day % 7 for day in found[4]}
    return tuple(tuple(sorted(numbers)) for numbers in found)


def next_time(text, after):
    minutes, hours, days, months, weekdays = parse_cron(text)
    fields = _split(text)
    either = not fields[2].startswith("*") and not fields[4].startswith("*")
    day = after.replace(hour=0, minute=0, second=0, microsecond=0)
    for _ in range(8 * 366):
        of_month, of_week = day.day in days, day.isoweekday() % 7 in weekdays
        if day.month in months and (of_month or of_week if either else of_month and of_week):
            for hour in hours:
                for minute in minutes:
                    found = day.replace(hour=hour, minute=minute)
                    if found > after:
                        return found
        day += timedelta(1)
    return None
