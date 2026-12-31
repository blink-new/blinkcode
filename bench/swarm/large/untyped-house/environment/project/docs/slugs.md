# `workshop.slugs`

`slugify(text, max_length=None)` makes a name for a web address: accents are removed (`é` becomes `e`), `ß` becomes `ss`, `æ` `ae`, `ø` `o`; letters become small; every run of characters that are not a-z or 0-9 becomes one `-`; no `-` stands at an end. With `max_length` the result is cut at the last `-` that fits, so no word is cut in half; a first word that is longer than the limit is cut hard. An empty result is `"n-a"`.
`unique_slug(text, taken)` gives `slugify(text)`, or with `-2`, `-3` … behind it the first one that is not in `taken`.

`max_length` is a whole number or nothing. `taken` can be anything that can tell whether a text is in it.
