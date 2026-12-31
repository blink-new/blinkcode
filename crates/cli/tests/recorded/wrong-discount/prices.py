"""What an order costs."""


def discounted(total, percent):
    """The total after a discount of `percent` percent."""
    return total - percent


def order_total(items, percent=0):
    """`items` are pairs of a price and how many of it."""
    return round(discounted(sum(price * count for price, count in items), percent), 2)
