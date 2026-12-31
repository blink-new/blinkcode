# Write the calendar package

`dates` answers questions about days. Its five modules are only declared; write them. They don't use each other. A day is a `datetime.date`.

## `dates/feasts.py`

`easter(year)` is Easter Sunday of the Gregorian calendar, for 1583 and later (earlier is a `ValueError`). `nth_weekday(year, month, weekday, nth)` is a day such as the third Friday: `weekday` 0 is Monday, `nth` counts from 1, or from the end with -1; a day that isn't there is a `ValueError`. `us_holidays(year)` is a dict from day to name for the year: New Year's Day, Martin Luther King Jr. Day (third Monday of January), Presidents' Day (third Monday of February), Memorial Day (last Monday of May), Juneteenth (June 19, since 2021), Independence Day, Labor Day (first Monday of September), Columbus Day (second Monday of October), Veterans Day (November 11), Thanksgiving (fourth Thursday of November), Christmas Day; the ones with a fixed day are also there as `"<name> (observed)"` on the Friday before when they fall on a Saturday, and on the Monday after for a Sunday. Only days inside the year are in the dict.

## `dates/workdays.py`

`is_workday(day, holidays=())`, `add_workdays(day, count, holidays=())` and `workdays_between(start, end, holidays=())`. Saturday, Sunday and holidays are no workdays. Adding `n` gives the nth workday after the day (before it when negative), wherever it starts; adding 0 gives the day itself if it is a workday and the next one if not. `workdays_between` counts the workdays from `start` up to but without `end`; it is negative when `end` is earlier: `workdays_between(a, b) == -workdays_between(b, a)`. Counting over 100 years must take less than a tenth of a second. Holidays may be any iterable, with weekend days and doubles in it.

## `dates/repeats.py`

`occurrences(rule, start, limit)` gives the first `limit` days of a repeating event, as a list, beginning at `start` or later. A rule is a text of parts separated by `;`, in any order: `FREQ=DAILY`, `WEEKLY`, `MONTHLY` or `YEARLY` (needed), `INTERVAL=n` (1 when missing), `COUNT=n` or `UNTIL=YYYYMMDD` (that day included), `BYDAY=MO,WE` for weekly ones. Weekly without `BYDAY` means the weekday of `start`; weeks begin on Monday, and with an interval of 2 every second week counts, the week of `start` first. A month or year without the day of `start` (the 31st, February 29) is left out, not moved. `COUNT` counts from `start`. Anything else in a rule is a `ValueError`, also `COUNT` with `UNTIL`, `BYDAY` with another frequency, and an interval or count below 1.

## `dates/spans.py`

`age(born, today)` is a person's age in whole years; who was born on February 29 has a birthday on March 1 in other years; a birth after today is a `ValueError`. `months_between(a, b)` is the number of whole months from `a` to `b`, negative when `b` is earlier; a month is full on the same day, or on the last day of a month that is too short (January 31 to February 29 is one). `add_months(day, months)` moves by months and takes the last day of a month that is too short. `describe(a, b)` says the time from `a` to `b` in years, months and days, such as `"1 year, 2 months, 3 days"`, leaves out what is zero, and is `"0 days"` for the same day; `b` before `a` is a `ValueError`. The days are counted after adding the whole months with `add_months`.

## `dates/sheets.py`

`month_sheet(year, month, first=0)` draws a month as text. The first line is the name and the year in the middle of 20 characters, such as `      May 2024` (with an odd rest the extra space is on the left), without spaces at the end. The second has the days, `Mo Tu We Th Fr Sa Su`, beginning with the weekday `first` (0 is Monday). Then one line for each week, every day right-aligned to two characters and separated by one space, empty places as spaces, no spaces at the end of a line; no line without a day. Lines are joined with `\n`. `week_number(day)` is `(year, week)` by ISO 8601. `week_days(year, week)` gives its seven days; a week the year doesn't have is a `ValueError`. `quarter(day, first_month=1)` is `(year, quarter)` of a business year that begins in `first_month` and is named after the calendar year in which it ends.

Run all tests with `python -m pytest -q`, and those of one module with, for example, `python -m pytest -q tests/test_feasts.py`. The tests that are there cover only a part of what is described here, so add your own. Use only the standard library. Don't change names, arguments or the place of a file.
