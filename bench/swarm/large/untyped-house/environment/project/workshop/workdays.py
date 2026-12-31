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
