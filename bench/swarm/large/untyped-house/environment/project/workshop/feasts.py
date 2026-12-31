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
