# Repair eight faults in the shop

The package `shop` runs a small web shop. Eight faults were reported, one in each of eight modules, and each is described here as the person who met it wrote it down, with the rule that should hold. Find the causes and repair them. The rest of each module is right and must go on working as it does.

## `shop/cart.py`

"I added the same shirt twice and the second line replaced the first. And when I took one of three away, all were gone." Rule: `add(sku, price, count=1)` adds to the count of a line that has the same `sku` and price; another price is a line of its own. `remove(sku, count=1)` takes away that many, from the line added last first, and drops lines that reach zero; removing more than there are is a `ValueError` and changes nothing.

## `shop/coupons.py`

"The code WELCOME took 10% off again although I had used it, just written in small letters. And two codes together made the order cost less than nothing." Rule: codes are the same in any case and with spaces around them; a person can use each once; the discount is never larger than the sum; percentages are taken from what the codes before left, and rounded down to whole cents.

## `shop/stock.py`

"Two people bought the last lamp. And after my payment failed, the lamp never came back." Rule: `reserve(order, items)` sets aside all items of an order or none, and raises `OutOfStock` otherwise; what is set aside by others isn't free. `release(order)` gives everything back, `ship(order)` takes it out for good; both raise a `KeyError` for an order that has nothing set aside. An order that reserves again gets the new items instead of the old ones; if they aren't free, it keeps the old ones.

## `shop/shipping.py`

"Shipping to the islands was free for a tiny parcel, and a parcel of exactly 2 kg cost as much as one of 5 kg." Rule: each step of a zone holds up to and including its weight in grams; an order from 50.00 on ships free inside the country only (`"home"`); a parcel that is heavier than the last step is sent as several: as many full ones of the largest step as fit, and one for the rest. An unknown zone is a `KeyError`, a weight of zero or less a `ValueError`.

## `shop/search.py`

"Searching for `cafe` doesn't find the `Café crème` cups, and page 2 begins with the last item of page 1." Rule: all words of the search must begin a word of the title, whatever the case and accents. Hits whose title begins with the first word come first, then by title, both without regard to case and accents. `find(query, page=1, size=10)` gives `(hits, pages)`; `pages` is how many there are, at least 1; a page behind the last is empty, one below 1 is a `ValueError`.

## `shop/reviews.py`

"One angry person can push a new product to the bottom, a rating of 0 went through, and changing my review counted it twice." Rule: stars are whole numbers from 1 to 5 (`True` isn't one); each person has one review for a product, and a new one replaces it; `average(product)` is rounded to one decimal, halves up, `None` without reviews. `best(count)` ranks products by `(sum of stars + 5 * 3) / (reviews + 5)`, the highest first, then more reviews, then the name.

## `shop/invoices.py`

"The invoice for December 31 got the first number of the new year, and invoice 1000 broke the list because its number is sorted before 999." Rule: numbers are `YEAR-NNNNN` with five digits, counted from 1 for each year of the invoice's own day; `create(day, lines)` gives the number; days may come in any order; `listing(year)` gives the numbers of a year in the order in which they were made; `total(number)` adds up `(price, count, tax percent)` lines with each line's tax rounded half up.

## `shop/accounts.py`

"I could log in with the link from last week, my mail address in capital letters made a second account, and after five wrong tries I was let in with the sixth." Rule: addresses are the same in any case and with spaces around them; a second account for one is a `ValueError`. `link(mail, now)` gives a new token that works once and for 900 seconds (at 900 no more); a newer one makes the older ones worthless. After five wrong passwords in a row an account is locked for 600 seconds from the fifth on, also for the right one; tries while it is locked count for nothing; the right one starts the count anew.

Run all tests with `python -m pytest -q`, and those of one module with, for example, `python -m pytest -q tests/test_cart.py`. The tests that are there cover only a part of what is described here, so add your own. Use only the standard library. Don't change names, arguments or the place of a file.
