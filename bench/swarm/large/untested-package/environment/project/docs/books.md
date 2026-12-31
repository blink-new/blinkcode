# `everyday.books`

`is_isbn(text)` checks ISBN-10 and ISBN-13: hyphens or spaces between the parts are allowed anywhere between two characters, but not two in a row; the last sign of an ISBN-10 may be `X` or `x` for ten; an ISBN-13 begins with 978 or 979. `to_isbn13(text)` gives the thirteen digits of either kind without separators, `to_isbn10(text)` the ten, with a capital `X`; what has no ISBN-10 (979) and what is wrong is a `ValueError`.

Spaces at both ends are not forgiven unless it is said, and digits are only 0 to 9.
