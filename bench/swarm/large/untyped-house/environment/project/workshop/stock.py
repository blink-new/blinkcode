class OutOfStock(Exception):
    pass


class Stock:
    def __init__(self, counts):
        self._counts = dict(counts)
        self._held = {}

    def free(self, sku, but=None):
        """How many nobody has set aside, not counting what the order `but` holds."""
        held = sum(items.get(sku, 0) for order, items in self._held.items() if order != but)
        return self._counts.get(sku, 0) - held

    def reserve(self, order, items):
        for sku, count in items.items():
            if self.free(sku, but=order) < count:
                raise OutOfStock(sku)
        self._held[order] = dict(items)

    def release(self, order):
        del self._held[order]

    def ship(self, order):
        for sku, count in self._held.pop(order).items():
            self._counts[sku] -= count
