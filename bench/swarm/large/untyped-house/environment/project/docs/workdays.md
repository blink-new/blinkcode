# `workshop.workdays`

`is_workday(day, holidays=())`, `add_workdays(day, count, holidays=())` and `workdays_between(start, end, holidays=())`. Saturday, Sunday and holidays are no workdays. Adding `n` gives the nth workday after the day (before it when negative), wherever it starts; adding 0 gives the day itself if it is a workday and the next one if not. `workdays_between` counts the workdays from `start` up to but without `end`; it is negative when `end` is earlier: `workdays_between(a, b) == -workdays_between(b, a)`. Counting over 100 years must take less than a tenth of a second. Holidays may be any iterable, with weekend days and doubles in it.

A day is a `date`. Holidays can be anything that can be gone through once.
