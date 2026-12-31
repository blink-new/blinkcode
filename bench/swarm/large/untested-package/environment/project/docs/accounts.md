# `everyday.accounts`

`is_iban(text)` checks an IBAN: small or capital letters, single spaces between characters allowed; two letters, two digits, then letters and digits, 15 to 34 in all; for DE 22, FR 27, GB 22, NL 18, ES 24, CH 21, NO 15 and BE 16 characters exactly; and the rest after moving the first four to the end and turning letters into 10 to 35 is 1 when divided by 97. `format_iban(text)` gives it in capital letters in groups of four with spaces; a wrong one is a `ValueError`. `make_iban(country, account)` puts the right two check digits (02 to 98) between the two, without spaces, whether or not the account has some; when no right IBAN comes out it is a `ValueError`.

Spaces at both ends are not forgiven unless it is said, and digits are only 0 to 9.
