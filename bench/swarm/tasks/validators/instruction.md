# Write the validators

`validators` checks numbers and names that people type in. Its six modules are only declared; write them. They don't use each other. Wherever a text is checked, spaces at both ends are not forgiven unless it is said, and digits are only 0 to 9.

## `validators/cards.py`

`is_card(text)` tells whether a card number is right: 12 to 19 digits, single spaces or single hyphens between digits are allowed (not both kinds in one number), and the Luhn sum fits. `brand(text)` gives `"visa"` (begins with 4; 13, 16 or 19 digits), `"mastercard"` (51 to 55 or 2221 to 2720; 16 digits), `"amex"` (34 or 37; 15 digits), `"discover"` (6011, 65 or 644 to 649; 16 digits), or `None` for others and for wrong numbers. `mask(text)` replaces every digit but the last four with `*` and keeps the separators; a wrong number is a `ValueError`.

## `validators/books.py`

`is_isbn(text)` checks ISBN-10 and ISBN-13: hyphens or spaces between the parts are allowed anywhere between two characters, but not two in a row; the last sign of an ISBN-10 may be `X` or `x` for ten; an ISBN-13 begins with 978 or 979. `to_isbn13(text)` gives the thirteen digits of either kind without separators, `to_isbn10(text)` the ten, with a capital `X`; what has no ISBN-10 (979) and what is wrong is a `ValueError`.

## `validators/accounts.py`

`is_iban(text)` checks an IBAN: small or capital letters, single spaces between characters allowed; two letters, two digits, then letters and digits, 15 to 34 in all; for DE 22, FR 27, GB 22, NL 18, ES 24, CH 21, NO 15 and BE 16 characters exactly; and the rest after moving the first four to the end and turning letters into 10 to 35 is 1 when divided by 97. `format_iban(text)` gives it in capital letters in groups of four with spaces; a wrong one is a `ValueError`. `make_iban(country, account)` puts the right two check digits (02 to 98) between the two, without spaces, whether or not the account has some; when no right IBAN comes out it is a `ValueError`.

## `validators/addresses.py`

`parse_ipv4(text)` gives the number of an address such as `192.168.0.1`: four numbers from 0 to 255 without needless zeros; anything else is a `ValueError`. `format_ipv4(number)` is the way back, with a `ValueError` for a number that is no address. `in_network(address, network)` tells whether an address lies in one such as `10.0.0.0/8`; its length is 0 to 32, also without needless zeros, and bits of the network behind it must be zero, or it is a `ValueError`; without `/` it means the one address. `merge(networks)` gives the smallest sorted list of networks that covers exactly the same addresses: those inside others are dropped, and two halves become one, again and again; each is written with its length, a single address with `/32`.

## `validators/passwords.py`

`problems(password, name="", forbidden=())` gives a list of what is wrong with a password, in this order, or an empty one: `"short"` (fewer than 10 characters), `"long"` (more than 72 bytes in UTF-8), `"case"` (no small or no capital letter), `"digit"` (no digit 0-9), `"name"` (holds the name, if that has at least 3 characters, in any case, forwards or backwards), `"repeat"` (one character four or more times in a row), `"run"` (four or more characters that follow each other in the alphabet or as digits, up or down, in any case, such as `4321` or `aBcD`; `9` and `0` are no neighbours), `"forbidden"` (is one of `forbidden`, in any case).

## `validators/names.py`

`is_host(text)` checks a host name: 1 to 253 characters, parts between dots of 1 to 63 of a-z, A-Z, 0-9 and `-`, none beginning or ending with `-`, one dot at the end allowed (and not counted), and the last part not only digits. `is_email(text)` checks an address: one `@` outside quotes isn't supported, so exactly one `@`; before it 1 to 64 of letters, digits and ``.!#$%&'*+/=?^_`{|}~-``, with no dot at an end and no two in a row; after it a host with at least two parts and no dot at the end; 254 characters at most. Only ASCII counts. `split_host(text)` gives `(sub, domain)` where the domain is the last two parts, or the last three when they end in `co.uk`, `com.au`, `co.jp` or `com.br`, in small letters; `sub` is `""` when there is none; what is no host, or has fewer parts than that, is a `ValueError`.

Run all tests with `python -m pytest -q`, and those of one module with, for example, `python -m pytest -q tests/test_cards.py`. The tests that are there cover only a part of what is described here, so add your own. Use only the standard library. Don't change names, arguments or the place of a file.
