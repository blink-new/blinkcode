class Cart:
    """Lines of a cart, in the order in which they were added."""

    def __init__(self):
        self.lines = []

    def add(self, sku, price, count=1):
        if count < 1:
            raise ValueError("count must be at least 1")
        for line in self.lines:
            if line["sku"] == sku and line["price"] == price:
                line["count"] = count
                return
        self.lines.append({"sku": sku, "price": price, "count": count})

    def count(self, sku=None):
        return sum(line["count"] for line in self.lines if sku is None or line["sku"] == sku)

    def remove(self, sku, count=1):
        if count > self.count(sku):
            raise ValueError(f"there are fewer {sku} in the cart")
        for line in reversed(self.lines):
            if line["sku"] == sku:
                line["count"] = 0
                break
        self.lines = [line for line in self.lines if line["count"]]

    def total(self):
        return sum(line["price"] * line["count"] for line in self.lines)
