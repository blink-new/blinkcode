# Repair seven faults in the sensor station

The package `station` collects what weather sensors send. Seven faults were reported, one in each of seven modules, each described here as it was seen, with the rule that should hold. Find the causes and repair them. The rest of each module is right and must go on working as it does.

## `station/frames.py`

"Frames with a wrong checksum are taken, and when a frame arrives in two pieces it is lost." Rule: a frame is `0x7e`, one byte for the length of the payload, the payload, and one byte that makes the sum of length, payload and itself divisible by 256. `feed(data)` takes any piece of the stream and gives the payloads that are complete now, in order. When the sum is wrong, reading goes on right after that `0x7e`, because a real frame may begin inside. Bytes between frames are skipped.

## `station/values.py`

"It is -5 degrees outside and the display says 6548.6. And the pressure is off by a factor when the scale says tenths." Rule: `decode(payload)` reads one reading after the other: a byte for the kind, then the value with the high byte first: 1 is temperature, signed 16 bits in tenths of a degree; 2 is humidity, one byte in percent; 3 is pressure, unsigned 16 bits in tenths of a hectopascal; 4 is wind, unsigned 16 bits in hundredths of metres a second, and then a byte for the direction in steps of 1.5 degrees. It gives a dict with `temperature`, `humidity`, `pressure`, `wind` and `direction` for what is there; the last of a kind counts. An unknown kind and a value that is cut off are a `ValueError`; so are a humidity above 100 and a direction of 240 or more.

## `station/winds.py`

"Wind from 350 and from 10 degrees gives a mean of 180, which is south, and calm hours pull the direction to the north." Rule: `mean_direction(samples)` takes `(speed, degrees)` pairs and gives the direction of the sum of the arrows, 0 up to but without 360, rounded to one decimal, or `None` when the arrows cancel each other out (shorter than a millionth of all speeds together) or there is no wind at all. `name(degrees)` is one of the 16 names from `N` over `NNE` to `NNW`; each holds for 22.5 degrees around its middle, the lower edge included; any number of degrees works. `gust(samples)` is the largest mean speed of three samples in a row, or of all when there are fewer; `None` without samples.

## `station/smoothing.py`

"One sensor sent 999 for a second and the whole hour's mean was useless, and the first values of the curve are missing." Rule: `median(values, width=3)` replaces each value by the median of the `width` values around it (an odd number, otherwise a `ValueError`); at the ends only those that exist count, and of an even number the mean of the two in the middle. `without_spikes(values, most)` replaces a value that is more than `most` away from both neighbours, on the same side, by the mean of the two; the first and last stay; neighbours are the given values. `every(values, count)` gives the mean of each group of `count`, the last group may be smaller. `None` stands for a missing value: it stays `None` in the first two and counts for nothing; a group without any value is `None`.

## `station/alarms.py`

"The frost alarm rings every minute while the temperature dances around zero, and it never rang on the night the sensor failed." Rule: an alarm for low values begins when a value is below `limit` and ends when one is at or above `limit + margin`; `Alarm(limit, margin, silence)` gives from `see(time, value)` one of `"on"`, `"off"`, `"lost"`, `"back"` or `None`. `value` is `None` when the sensor sent nothing: when the last real value (or the first call) is `silence` or more seconds ago, it is `"lost"`, once; the next real value gives `"back"`, and whether the alarm is on is looked at with the value after that one only if this one doesn't change it: if the alarm must begin or end with this very value, the answer is `"on"` or `"off"` instead of `"back"`.

## `station/storage.py`

"After midnight the values of the last minute are in the wrong day, and asking for a whole day forgets the first value." Rule: `put(time, value)` keeps values by day in UTC, whatever the zone of the aware `datetime`; a naive one is a `ValueError`; a second value for the same moment replaces the first; times come in any order. `between(start, end)` gives `(time in UTC, value)` pairs from `start`, included, to `end`, not included, in order. `days()` lists the dates that have values, in order. `extremes(day)` is `(lowest, highest)` of that date, `None` without values. `forget_before(day)` drops all days before a date and gives how many values went.

## `station/reports.py`

"The table shows `-0.0`, the arrows point the wrong way, and one station without data breaks the whole report." Rule: `table(rows)` takes `(name, before, now)` with numbers or `None` and gives lines of text: the name filled to the longest, two spaces, `now` with one decimal (halves away from zero, never `-0.0`) right-aligned in 6 places, a space, and `^` when it rose by at least 0.5 since `before`, `v` when it fell by at least 0.5, `=` otherwise; without `now` there is `     -` instead of the number and without either there is no sign; no spaces at the end. The coldest is first, those without `now` last, and equal ones by name. `summary(rows)` is `"N stations, mean X.X, M missing"` with the mean of `now`, `"mean -"` when there is none, and `"1 station"` for one.

Run all tests with `python -m pytest -q`, and those of one module with, for example, `python -m pytest -q tests/test_frames.py`. The tests that are there cover only a part of what is described here, so add your own. Use only the standard library. Don't change names, arguments or the place of a file.
