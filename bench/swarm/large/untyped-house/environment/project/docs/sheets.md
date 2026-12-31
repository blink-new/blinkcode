# `workshop.sheets`

`month_sheet(year, month, first=0)` draws a month as text. The first line is the name and the year in the middle of 20 characters, such as `      May 2024` (with an odd rest the extra space is on the left), without spaces at the end. The second has the days, `Mo Tu We Th Fr Sa Su`, beginning with the weekday `first` (0 is Monday). Then one line for each week, every day right-aligned to two characters and separated by one space, empty places as spaces, no spaces at the end of a line; no line without a day. Lines are joined with `\n`. `week_number(day)` is `(year, week)` by ISO 8601. `week_days(year, week)` gives its seven days; a week the year doesn't have is a `ValueError`. `quarter(day, first_month=1)` is `(year, quarter)` of a business year that begins in `first_month` and is named after the calendar year in which it ends.

A day is a `date`, everything else is a whole number or a text.
