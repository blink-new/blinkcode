# Write the scheduling package

`planning` works with times as whole numbers. Its five modules are only declared; write them. They don't use each other. A span is `(start, end)` with `end` not part of it; one that doesn't end after it starts is a `ValueError`.

## `planning/spans.py`

`union(spans)` gives sorted spans that cover the same time without touching or overlapping. `subtract(spans, others)` what is left of the first when the others are taken out, `intersect(spans, others)` what is in both; both sorted and joined in the same way. `covered(spans)` is the length of the union. `busiest(spans)` gives `(count, start, end)` of the first time with the most spans at once, as long as that number holds without a break, or `(0, None, None)` without spans. All stay quick for 50,000 spans.

## `planning/rooms.py`

`fits(spans)` tells whether one person can go to all meetings. `rooms(meetings)` takes a dict from name to span and gives a dict from name to room number, 0 and up, with as few rooms as possible: in order of start (then of name) each meeting gets the lowest room that is free. `most_meetings(meetings)` gives the names of as many as possible that don't overlap, in order of time; of the meetings that could be next, the one that ends first, then the first name. `free(busy, day, length)` takes a dict from person to spans and gives all spans inside `day` in which everybody has time for at least `length`.

## `planning/cron.py`

`parse_cron(text)` reads five fields (minute, hour, day of the month, month, day of the week) and gives a tuple of five sorted tuples of numbers. A field is a list with commas of `*`, a number, `a-b`, each with `/step` behind it or not (`5/15` means from 5 to the end); months and days may be three letters such as `jan` or `MON`; the week begins with 0 for Sunday, and 7 is Sunday too. Also `@hourly`, `@daily`, `@weekly`, `@monthly` and `@yearly`. What doesn't fit is a `ValueError`. `next_time(text, after)` is the first `datetime` later than `after` that fits, with seconds 0; when both days are limited (neither field begins with `*`), one of them is enough. When there is none in the next eight years it is `None`.

## `planning/projects.py`

`plan(tasks)` takes a dict from name to `(length, [names it needs])` and gives a dict from name to `(start, end, slack)`: each task starts as early as it can, the first at 0, and `slack` is how much later it could start without the whole ending later. A circle, an unknown name and a negative length are a `ValueError`. `critical(tasks)` lists the tasks without slack, by start and then name. `with_people(tasks, count)` gives a dict from name to `(start, end, person)` for `count` people (at least 1, else a `ValueError`) who each do one task at a time: whenever somebody is free, the lowest number takes, among the tasks whose needs are done, the one with the longest way to the end of the whole (its own length included), then the first name. Tasks of length 0 take a person, too, but no time.

## `planning/limits.py`

`Bucket(rate, size, clock)` allows `rate` calls a second on average and `size` at once: `take(count=1)` tells whether that many are allowed now and takes them; `wait(count=1)` gives the seconds until that many would be allowed (0 when now), or `None` when never; it begins full. A `rate` or `size` that isn't above 0 is a `ValueError`; a clock that goes back counts as standing still; the rounding errors of floats don't decide (at 10 a second the next one is allowed 0.1 seconds later). `Window(limit, seconds, clock)` allows at most `limit` calls in any `seconds` long stretch: `take()` tells whether one more is allowed and counts it; a call exactly `seconds` old counts no more. `backoff(attempt, base=1, most=60, random=None)` is the time before try number `attempt` (from 1): `base` doubled each time, at most `most`; with `random`, a function without arguments that gives 0 to 1, that share of it. It must work for attempt 5000.

Run all tests with `python -m pytest -q`, and those of one module with, for example, `python -m pytest -q tests/test_spans.py`. The tests that are there cover only a part of what is described here, so add your own. Use only the standard library. Don't change names, arguments or the place of a file.
