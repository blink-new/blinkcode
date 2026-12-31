# `workshop.spans`

`age(born, today)` is a person's age in whole years; who was born on February 29 has a birthday on March 1 in other years; a birth after today is a `ValueError`. `months_between(a, b)` is the number of whole months from `a` to `b`, negative when `b` is earlier; a month is full on the same day, or on the last day of a month that is too short (January 31 to February 29 is one). `add_months(day, months)` moves by months and takes the last day of a month that is too short. `describe(a, b)` says the time from `a` to `b` in years, months and days, such as `"1 year, 2 months, 3 days"`, leaves out what is zero, and is `"0 days"` for the same day; `b` before `a` is a `ValueError`. The days are counted after adding the whole months with `add_months`.

A day is a `date`, a count of months or years a whole number.
