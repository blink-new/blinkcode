# `everyday.durations`

`parse_duration(text)` gives the seconds of a time such as `1h 30m`, `2d4h`, `90s`, `1.5h` or `250ms` as a float. Units: `w`, `d`, `h`, `m`, `s`, `ms`, in this order, each at most once, with or without spaces between number and unit and between the parts; small or capital letters. Only the last number may have a fraction. A plain number means seconds. A `-` at the front makes all of it negative. Everything else is an error, an empty text too. `format_duration(seconds)` writes it back with the largest units first and none that is zero, such as `1d 2h 3s`; parts below a second as `ms`, rounded to whole ones (halves away from zero); `0s` for nothing; `-` in front when negative. Weeks are not used.

What can't be read is a `ValueError`, unless something else is said, and its message names the line where there are lines.
