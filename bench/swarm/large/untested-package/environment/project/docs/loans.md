# `everyday.loans`

`payment(cents, yearly_percent, months)` is the equal monthly payment of a loan, rounded up to a whole cent; the monthly rate is a twelfth of the yearly one; `yearly_percent` is a text, an int or a `Decimal`, never a float (a `TypeError`). `schedule(cents, yearly_percent, months)` gives one dict for each month with `month` (from 1), `interest`, `principal`, `payment` and `left`; the interest of a month is rounded half up to a cent; the last payment is whatever is left with its interest, so that the last `left` is 0; when rounding up pays it off early, the list ends early. Without interest the payment is the amount divided by the months, rounded up. Amounts or months below 1 and a negative rate are a `ValueError`.

It counts in whole cents and never in floats, unless it is said.
