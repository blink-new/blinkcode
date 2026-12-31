class Refused(ValueError):

    def __init__(self, reason):
        super().__init__(reason)
        self.reason = reason


class Vending:

    def __init__(self, slots, coins):
        raise NotImplementedError

    @property
    def credit(self):
        raise NotImplementedError

    def insert(self, coin):
        raise NotImplementedError

    def buy(self, slot):
        raise NotImplementedError

    def cancel(self):
        raise NotImplementedError

    def refill(self, slot, count):
        raise NotImplementedError

    def takings(self):
        raise NotImplementedError
