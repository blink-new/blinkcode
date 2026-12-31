# Write the money package

`money` counts in whole cents and never in floats, unless it is said. Its five modules are only declared; write them. They don't use each other.

## `money/splitting.py`

`split(cents, count)` divides an amount into `count` parts that differ by at most one cent and add up exactly; the larger parts come first, also for negative amounts (larger by their size). `by_weight(cents, weights)` divides in proportion: each part is first cut towards zero, then the cents that are left go one by one to the parts with the largest rest, the earlier one first when rests are equal. Weights are whole numbers, none negative, not all zero; a weight of zero never gets anything. A count below 1 or wrong weights are a `ValueError`.

## `money/writing.py`

`format_money(cents, currency="USD", locale="en")` writes an amount. Signs: USD `$`, EUR `€`, GBP `£`, JPY `¥`, CHF `CHF`; the yen has no smaller unit, so there `cents` are whole yen. Locales: `en` writes `-$1,234.50` (the sign of the currency in front without a space, but `CHF 5.00` with one; minus before all), `de` writes `-1.234,50 €`, `fr` writes `-1\u202f234,50\u00a0€` (narrow no-break space between thousands, no-break space before the sign), `de` uses a plain no-break space `\u00a0` before the sign too. An unknown currency or locale is a `ValueError`. `parse_money(text)` gives the cents of an amount as people write it: `1,234.50`, `1.234,50`, `$5`, `5 €`, `-3.5`, `(12.00)` for a negative one; the last `.` or `,` begins the fraction if one or two digits follow it, otherwise it separates thousands, which must be groups of three; signs of the five currencies and spaces around are skipped. Anything else is a `ValueError`.

## `money/loans.py`

`payment(cents, yearly_percent, months)` is the equal monthly payment of a loan, rounded up to a whole cent; the monthly rate is a twelfth of the yearly one; `yearly_percent` is a text, an int or a `Decimal`, never a float (a `TypeError`). `schedule(cents, yearly_percent, months)` gives one dict for each month with `month` (from 1), `interest`, `principal`, `payment` and `left`; the interest of a month is rounded half up to a cent; the last payment is whatever is left with its interest, so that the last `left` is 0; when rounding up pays it off early, the list ends early. Without interest the payment is the amount divided by the months, rounded up. Amounts or months below 1 and a negative rate are a `ValueError`.

## `money/taxes.py`

`income_tax(cents, brackets)`: brackets are `(from_cents, percent)` pairs in any order; each percent holds for the part of the income between its start and the next one; below the lowest start nothing is due. Percents are ints or texts such as `"12.5"`. The sum is rounded half up to a cent, once at the end. Two brackets with one start, and a negative income, are a `ValueError`. `sales_tax(lines, percent, included=False)` takes amounts of single lines and gives `(net, tax, gross)` of the whole: the tax is worked out for the sum and rounded half up (by its size, for negative sums as well); with `included` the amounts already hold it. `per_line(lines, percent)` gives the tax of each line so that they add up to the tax of the sum: each is cut towards zero, and the cents left go to the lines with the largest cut-off rest, the earlier first. Lines there are not negative.

## `money/ledger.py`

`Ledger()` keeps double-entry books. `post(day, lines, note="")` adds an entry of `(account, cents)` lines, positive for debit and negative for credit, and gives its number, counting from 1; the lines must add up to 0, there must be at least two, and none may be 0: otherwise a `ValueError` and nothing is added. `day` is an ISO text such as `2024-05-01`; entries may come in any order of days. `balance(account, until=None)` adds up what an account has, with the day `until` included; accounts are paths such as `assets:bank`, and `assets` includes everything below it, but not `assets2`. `trial(until=None)` is a dict of all accounts that were used and whose own balance isn't 0, sorted by name. `reverse(number, day)` posts the opposite of an entry and gives its number; an entry can be reversed only once, and an unknown number or a second time is a `ValueError`. `statement(account)` lists `(day, number, cents, balance)` for one account alone and what is below it, one row for each entry that changes it, sorted by day and then number.

Run all tests with `python -m pytest -q`, and those of one module with, for example, `python -m pytest -q tests/test_splitting.py`. The tests that are there cover only a part of what is described here, so add your own. Use only the standard library. Don't change names, arguments or the place of a file.
