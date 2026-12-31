# Write the log tools

`logtools` reads the logs of servers. Its five modules are only declared; write them. They don't use each other. Lines can be any iterable of texts, also a generator that is read once, with or without line breaks at the end.

## `logtools/access.py`

`parse_line(line)` reads one of the combined format, such as `1.2.3.4 - ann [10/Oct/2024:13:55:36 -0700] "GET /a?b=1 HTTP/1.1" 200 2326 "http://ref/" "Agent 1.0"`, into a dict with `ip`, `user` (`None` for `-`), `time` (an aware `datetime`), `method`, `path` (without the query), `query` (`""` when missing), `status` (int), `size` (int, 0 for `-`), `referrer` and `agent` (`None` for `-`); the last two may be missing in the line and are `None` then. `\"` and `\\` inside quotes mean `"` and `\`. A line that doesn't fit gives `None`. `totals(lines)` gives a dict with `requests`, `bytes`, `errors` (status 500 and above), `bad_lines` (those that don't fit, empty ones not counted) and `paths`: a list of `(path, count)` with the most frequent first and then by name.

## `logtools/visits.py`

`visits(events, gap=1800)` takes `(user, time, page)` tuples with times in seconds, in any order, and puts those of one user together until there are more than `gap` seconds without one. It gives a list of dicts with `user`, `start`, `end` and `pages` (in the order of time; events with one time stay as they came), sorted by start and then user. `funnel(visits, steps)` counts for each step how many visits reached it: the pages of the steps must come in this order, with others in between allowed. `returning(visits)` is the share of users with more than one visit, as a float; 0.0 without users.

## `logtools/numbers.py`

`percentile(values, p)` takes the nearest rank: the smallest value for which at least `p` percent of all are not larger; `p` from 0 to 100, 0 gives the smallest. No values or another `p` are a `ValueError`. `histogram(values, edges)` counts the values in `[edges[0], edges[1])`, `[edges[1], edges[2])` and so on, with one more count in front for those below the first edge and one at the end for those from the last edge on; edges that don't rise are a `ValueError`. `Rolling(seconds)` keeps the last times: `add(time, value)` with times that never fall (a `ValueError` otherwise), `sum()`, `count()`, `highest()` (`None` when empty) over the values whose time is later than the last added time minus `seconds`; all of them stay quick for 200,000 values.

## `logtools/joining.py`

`merge_logs(*logs)` puts several logs, each an iterable of `(time, text)` in order of time, together into one iterator in order of time; at one time the earlier log comes first. It reads no further than it must, so endless logs work. `join_lines(lines)` gives whole messages: a line that begins with a space or tab, `Caused by:` or `Traceback` belongs to the message before it (joined with `\n`), if there is one; empty lines are skipped; line breaks at the end are removed. `shorten(lines, most=3)` replaces a row of more than `most` equal lines by `most` of them and one line `(repeated N more times)`, `(repeated 1 more time)` for one. `shorten` and `join_lines` are generators that give what is finished as early as possible.

## `logtools/private.py`

`clean(text)` removes what must not be in a log: addresses of mail, with at least one dot behind the `@`, become `<email>`; IPv4 addresses `<ip>`, but not version numbers with more or fewer than four parts, nor numbers above 255; the value behind `password`, `token`, `secret` or `api_key` (any case; a `=` or `:` with spaces around it or not; with quotes around the value or not) becomes `***`, and the quotes stay; without quotes the value ends before white space, `,`, `;`, `&` or a quote; `Bearer` and `Basic` followed by a space keep that word and lose what follows, up to white space or a quote; card numbers of 13 to 16 digits with single spaces or hyphens between them that pass the Luhn check become `<card>`. `clean_dict(data)` gives a copy of nested dicts and lists with `clean` for every text, and `***` for every value whose key contains one of the four words in any case; other values and tuples stay what they are, with their insides cleaned.

Run all tests with `python -m pytest -q`, and those of one module with, for example, `python -m pytest -q tests/test_access.py`. The tests that are there cover only a part of what is described here, so add your own. Use only the standard library. Don't change names, arguments or the place of a file.
