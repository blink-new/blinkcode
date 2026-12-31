# `everyday.cards`

`is_card(text)` tells whether a card number is right: 12 to 19 digits, single spaces or single hyphens between digits are allowed (not both kinds in one number), and the Luhn sum fits. `brand(text)` gives `"visa"` (begins with 4; 13, 16 or 19 digits), `"mastercard"` (51 to 55 or 2221 to 2720; 16 digits), `"amex"` (34 or 37; 15 digits), `"discover"` (6011, 65 or 644 to 649; 16 digits), or `None` for others and for wrong numbers. `mask(text)` replaces every digit but the last four with `*` and keeps the separators; a wrong number is a `ValueError`.

Spaces at both ends are not forgiven unless it is said, and digits are only 0 to 9.
