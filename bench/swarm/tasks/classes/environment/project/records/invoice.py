def make_invoice(number, customer, cents, paid=False, notes=[]):
    return {"number": number, "customer": customer, "cents": cents, "paid": paid, "notes": notes}


def with_paid(item, value=True):
    item["paid"] = value
    return item


def total_cents(items):
    return sum(item["cents"] for item in items)


def by_customer(items):
    found = {}
    for item in items:
        found.setdefault(item["customer"], []).append(item)
    return found
