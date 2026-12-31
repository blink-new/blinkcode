# `workshop.wrapping`

`wrap(text, width)` breaks one paragraph into lines of at most `width` characters, as a list. Words are separated by any white space. As many words as fit go on a line, with one space between them. A word that is longer than `width` is split into pieces of `width`; the piece that is left begins the next line and other words may follow it. A width below 1 is a `ValueError`. A text without words gives an empty list.
`justify(text, width)` does the same and fills every line but the last to exactly `width` with more spaces between the words, as evenly as possible; the gaps on the left get the extra ones. A line with one word stays as it is.

`width` is a whole number.
