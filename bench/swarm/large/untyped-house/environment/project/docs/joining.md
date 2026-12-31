# `workshop.joining`

`merge_logs(*logs)` puts several logs, each an iterable of `(time, text)` in order of time, together into one iterator in order of time; at one time the earlier log comes first. It reads no further than it must, so endless logs work. `join_lines(lines)` gives whole messages: a line that begins with a space or tab, `Caused by:` or `Traceback` belongs to the message before it (joined with `\n`), if there is one; empty lines are skipped; line breaks at the end are removed. `shorten(lines, most=3)` replaces a row of more than `most` equal lines by `most` of them and one line `(repeated N more times)`, `(repeated 1 more time)` for one. `shorten` and `join_lines` are generators that give what is finished as early as possible.

An entry is a tuple of its time, a float, and a text. Logs and lines can be anything that can be gone through once, and what comes back is made while somebody goes through it.
