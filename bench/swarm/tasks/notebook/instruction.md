# Write the notebook program

`notebook` keeps notes in one file. Four of its modules stand by themselves; the fifth, `commands`, puts them together and uses all of them. All are only declared; write them. A note is a dict with `id` (int), `text`, `tags` (sorted list of texts), `created` and `changed` (texts such as `2024-05-01T10:00:00`).

## `notebook/texts.py`

`tags_of(text)` gives the tags in a text, sorted and once each: `#` followed by letters, digits, `-` or `_`, beginning with a letter, in small letters; not when a letter, digit, `#`, `&` or `/` stands before the `#`. `title_of(text)` is the first line that isn't empty, without `#` signs of a heading (one to six and a space) and without spaces at the ends, cut to 60 characters with `…` as the last of them; `"(empty)"` when there is none. `rename_tag(text, old, new)` changes a tag wherever it is one, in any case, and nothing else. `links_of(text)` lists the numbers in `[[12]]`, in order and once each.

## `notebook/storage.py`

`load(path)` reads the notes from a JSON file and gives `{"next": 1, "notes": []}` when there is none; a file that can't be read as that is a `DamagedFile`, a `ValueError` whose message has the path. `save(path, data)` writes it as UTF-8 with an indent of 1 and readable letters, in such a way that a crash never leaves half a file (a new file in the same folder, then `os.replace`), makes missing folders, keeps the last version beside it as `<name>.bak` when there was one, and leaves nothing else behind, also when writing fails. `add(data, text, tags, now)` gives the new note and puts it into the data; numbers are never used again. `find(data, number)` gives a note or `None`, `remove(data, number)` takes it out and gives it, or `None`.

## `notebook/search.py`

`search(notes, query)` gives the notes that fit all parts of a query, separated by white space: `#tag` (the note has this tag; `#work-*` any that begins so), a word (somewhere in the text, whatever the case), `"two words"` (as they stand), `since:2024-05-01` and `until:2024-05-01` (compared with the day of `changed`, both included; one with a day that doesn't exist fits nothing), and a `-` before any of these for the opposite. An empty query fits all. The order: how often the plain words and quoted parts that aren't negated come in the text, all together, the highest first; then `changed`, the latest first; then the number, the highest first. `snippet(text, query, width=60)` gives the surroundings of the first word of the query that is found (not negated, no tag), at most `width` characters without the `…` at each end where something was cut, line breaks as spaces, and the found word as near to the middle as possible; without such a word the beginning.

## `notebook/rendering.py`

`ago(then, now)` says how long ago a time was (both texts such as `2024-05-01T10:00:00`): `just now` below a minute (and for the future), `5 min ago`, `3 h ago`, `yesterday` (the day before, by the calendar, from 24 hours on or when the day changed at least 12 hours ago), `4 days ago` up to 6 by the calendar, then the day `2024-05-01`. `table(rows, width=80)` takes `(number, title, tags, when)` rows and gives lines: the number right-aligned to the widest, two spaces, the title, two spaces, the tags as `#a #b`, two spaces and `when`, right-aligned at the end of the line; the title takes what is left (at least 10) and is cut with `…`; without tags, and without `when`, the gap for them is left out in that line. `highlight(text, words, start="[", end="]")` puts signs around every place where one of the words stands, whatever the case; places that overlap or touch become one.

## `notebook/commands.py`

This module uses the other four. `run(words, path, now, read=None)` does one command and gives `(exit code, output)`:

- `add <words…>`: the words joined with spaces are the text; `add -` takes the text from `read()`. Output `added 3`. The tags are those in the text. An empty text: exit code 2, `nothing to add`.
- `list [query…]`: the found notes as a table of `rendering.table` with 80 characters: number, `texts.title_of`, tags, `rendering.ago` of `changed`. Nothing found: exit code 1, `no notes`.
- `show <number>`: the text; then, if the text has links to notes that exist, an empty line and for each `-> 3 <its title>`; and if others link to it, the same way `<- 5 <its title>`, by number, after the first ones without another empty line between.
- `edit <number> <words…>` (or `-`): replaces the text, its tags and `changed`. Output `changed 3`. An empty text is refused as with `add`.
- `rm <number…>`: `removed 3, 4`, each number once; if one of them doesn't exist, nothing is removed.
- `tags`: one line for each tag, `home 3`, the most used first, then by name; `no tags`, exit code 1, without any.
- `rename <old> <new>`: changes the tag in all texts (a `#` in front of either is allowed); `renamed in 2 notes` (`1 note`); `changed` stays as it is; `new` must be a tag by the rule of `texts`, otherwise exit code 2, `not a tag: <new>`; exit code 1 and `no notes with #old` when none has it.
- `grep <query…>`: for each found note `3: <snippet>`, with the plain words of the query highlighted by `[` and `]` (no tags, dates or negated parts); nothing found is as with `list`.

A number that isn't one (anything but digits): exit code 2, `not a number: x`. An unknown note: exit code 1, `no note 9`. No or an unknown command, or missing words: exit code 2 and a text that begins with `usage:`. A damaged file: exit code 3 and the message of the error. The file is written only when something changed.

`commands` can only be tried out once the other four modules are there.

Run all tests with `python -m pytest -q`, and those of one module with, for example, `python -m pytest -q tests/test_texts.py`. The tests that are there cover only a part of what is described here, so add your own. Use only the standard library. Don't change names, arguments or the place of a file.
