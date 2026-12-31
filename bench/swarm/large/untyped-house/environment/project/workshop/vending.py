class Refused(ValueError):
    def __init__(self, reason):
        super().__init__(reason)
        self.reason = reason


class Vending:
    def __init__(self, slots, coins):
        self._slots = {slot: list(about) for slot, about in slots.items()}
        self._coins = dict(coins)
        self._put = []

    @property
    def credit(self):
        return sum(self._put)

    def insert(self, coin):
        if type(coin) is not int or coin not in (5, 10, 20, 50, 100, 200):
            raise ValueError(f"{coin} is no coin")
        self._put.append(coin)

    def buy(self, slot):
        if slot not in self._slots:
            raise Refused("unknown")
        name, price, count = self._slots[slot]
        if count < 1:
            raise Refused("sold out")
        if self.credit < price:
            raise Refused("credit")
        coins = dict(self._coins)
        for coin in self._put:
            coins[coin] = coins.get(coin, 0) + 1
        change = _change(self.credit - price, coins)
        if change is None:
            raise Refused("change")
        for coin in change:
            coins[coin] -= 1
        self._coins, self._put = coins, []
        self._slots[slot][2] -= 1
        return name, change

    def cancel(self):
        back, self._put = self._put, []
        return back

    def refill(self, slot, count):
        if slot not in self._slots or count < 0:
            raise ValueError("it can't be refilled")
        self._slots[slot][2] += count

    def takings(self):
        return sum(coin * count for coin, count in self._coins.items())


def _change(cents, coins):
    """The fewest coins for every sum, one kind of coin after the other."""
    best = {0: []}
    for coin in sorted(coins, reverse=True):
        now = {}
        for total, some in best.items():
            for more in range(min(coins[coin], (cents - total) // coin) + 1):
                reached = total + more * coin
                if reached not in now or len(some) + more < len(now[reached]):
                    now[reached] = some + [coin] * more
        best = now
    return best.get(cents)
