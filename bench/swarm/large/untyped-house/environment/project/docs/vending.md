# `workshop.vending`

`Vending(slots, coins)` sells: `slots` is a dict from slot to `(name, price, count)`, `coins` one from coin in cents to how many it has for change. `insert(coin)` takes 5, 10, 20, 50, 100 or 200; `credit` is what was put in. `buy(slot)` gives `(name, change)`, the change as a list of coins, largest first, with as few coins as possible from all it has (what was put in belongs to it); the credit is 0 afterwards. It refuses with a `Refused` (a `ValueError`) whose `reason` is `"unknown"`, `"sold out"`, `"credit"` or `"change"`, looked at in this order, and the credit stays. `cancel()` gives the very coins back that were put in, as they came. `refill(slot, count)` and `takings()` (what the coins in it are worth, without the credit) are for the owner; refilling a negative number is an error.

Coins, prices and counts are whole numbers. What is in a slot is a tuple of a name, a price and a count. Slots and coins are only read.
