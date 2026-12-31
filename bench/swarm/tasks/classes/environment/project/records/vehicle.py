def make_vehicle(plate, brand, km, electric=False, repairs=[]):
    return {"plate": plate, "brand": brand, "km": km, "electric": electric, "repairs": repairs}


def with_electric(item, value=True):
    item["electric"] = value
    return item


def total_km(items):
    return sum(item["km"] for item in items)


def by_brand(items):
    found = {}
    for item in items:
        found.setdefault(item["brand"], []).append(item)
    return found
