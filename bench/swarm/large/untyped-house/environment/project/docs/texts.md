# `workshop.texts`

`tags_of(text)` gives the tags in a text, sorted and once each: `#` followed by letters, digits, `-` or `_`, beginning with a letter, in small letters; not when a letter, digit, `#`, `&` or `/` stands before the `#`. `title_of(text)` is the first line that isn't empty, without `#` signs of a heading (one to six and a space) and without spaces at the ends, cut to 60 characters with `…` as the last of them; `"(empty)"` when there is none. `rename_tag(text, old, new)` changes a tag wherever it is one, in any case, and nothing else. `links_of(text)` lists the numbers in `[[12]]`, in order and once each.

Everything is a text, only a link is a whole number.
