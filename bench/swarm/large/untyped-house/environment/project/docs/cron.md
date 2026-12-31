# `workshop.cron`

`parse_cron(text)` reads five fields (minute, hour, day of the month, month, day of the week) and gives a tuple of five sorted tuples of numbers. A field is a list with commas of `*`, a number, `a-b`, each with `/step` behind it or not (`5/15` means from 5 to the end); months and days may be three letters such as `jan` or `MON`; the week begins with 0 for Sunday, and 7 is Sunday too. Also `@hourly`, `@daily`, `@weekly`, `@monthly` and `@yearly`. What doesn't fit is a `ValueError`. `next_time(text, after)` is the first `datetime` later than `after` that fits, with seconds 0; when both days are limited (neither field begins with `*`), one of them is enough. When there is none in the next eight years it is `None`.

`parse_cron` gives a tuple of exactly five, each a tuple of any number of whole numbers.
