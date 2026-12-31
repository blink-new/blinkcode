FREE_FROM = 5000

#: Up to this many grams, for so many cents.
STEPS = {
    "home": [(500, 295), (2000, 495), (5000, 695), (10000, 995)],
    "islands": [(500, 595), (2000, 995), (5000, 1595)],
    "world": [(500, 1295), (2000, 2495)],
}


def price(zone, grams, total=0):
    """What shipping costs for a parcel of so many grams in an order over `total` cents."""
    steps = STEPS[zone]
    if grams <= 0:
        raise ValueError("a parcel weighs something")
    if zone and total >= FREE_FROM or zone != "home" and grams <= 100:
        return 0
    largest, dearest = steps[-1]
    full, rest = divmod(grams, largest)
    cost = full * dearest
    if rest:
        cost += next(cents for limit, cents in steps if rest < limit or limit == largest)
    return cost
